//! `compose.placement` (Placement): moves, turns and scales any field (plan 3.8).
//!
//! Inputs `height`, `mask`, `scalar`, `color` (all optional); each connected input gives the
//! output of the same name and kind, placed by one [`Transform2D`]. The height also gets a
//! z scale and z offset: `out = coverage * z_scale * h(q) + z_offset`. Masks are clamped to
//! 0..1. Pull: `input_regions` declares, per input, the source region the transformed output
//! region reads ([`xform::source_region`]), on the reading level of the scale.
//!
//! Limit (plan 2.5): above 8K a rotated or strongly scaled source is read from a world field at
//! 8K (the tiled evaluator does this when a footprint spans more than 4 tile rows).

use crate::common::{Cancel, fetch_opt, metres, number};
use crate::xform::{
    self, EDGE_OPTIONS, EdgeMode, FILTER_OPTIONS, Filter, Grid, Sampler, Xform, pixel_centre,
};
use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{InputPlan, InputRequest, Node};
use terrane_core::ops::par;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// The field inputs (and outputs) of Placement, in order.
pub const PORTS: [(&str, FieldKind); 4] = [
    ("height", FieldKind::Height),
    ("mask", FieldKind::Mask),
    ("scalar", FieldKind::Scalar),
    ("color", FieldKind::Color),
];

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new("transform", "Transform", ParamKind::Transform2D)
        .group("Placement")
        .help(
            "Move, turn and scale the field. It turns and scales about the world centre. \
             Use the Move tool to drag it in the viewport.",
        ),
    number("z_scale", "Z scale", (-100.0, 100.0), (0.0, 2.0), 1.0)
        .group("Height")
        .help("Multiplies the height. 1 keeps it. Negative values turn it upside down.")
        .mutation(0.1),
    metres(
        "z_offset",
        "Z offset",
        (-100_000.0, 100_000.0),
        (-1000.0, 1000.0),
        0.0,
    )
    .group("Height")
    .help("Adds this many metres to the height after the z scale.")
    .mutation(0.1),
    ParamSpec::new(
        "edge",
        "Edge",
        ParamKind::Enum {
            options: EDGE_OPTIONS,
            default: "extend",
        },
    )
    .group("Placement")
    .help(
        "What to show where the moved field leaves the world. Extend reads the source there. \
         Clamp repeats the edge. Mirror reflects it. Wrap repeats the whole world. Cut leaves \
         it empty (zero).",
    ),
    ParamSpec::new(
        "filter",
        "Filter",
        ParamKind::Enum {
            options: FILTER_OPTIONS,
            default: "bicubic",
        },
    )
    .group("Placement")
    .help(
        "How values between pixels are read. Bicubic is smooth. Bilinear is softer. Nearest \
         keeps hard pixel steps, for id maps.",
    ),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Moves, turns and scales a field. Connect a height, a mask, a scalar map or a colour \
           map; each comes out placed the same way. Heights also get a z scale and offset.",
    tags: &["transform"],
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height).optional(),
        InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
        InputSpec::new("scalar", "Scalar", PortKind::Scalar)
            .optional()
            .combine(Combine::Choose),
        InputSpec::new("color", "Color", PortKind::Color).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("mask", "Mask", PortKind::Mask),
        OutputSpec::new("scalar", "Scalar", PortKind::Scalar),
        OutputSpec::new("color", "Color", PortKind::Color),
    ],
    locality: Locality::Pull,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 210.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 2,
    },
    ..NodeSpec::new("compose.placement", "Placement", "Compose")
};

/// The settings of one Placement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub xform: Xform,
    pub z_scale: f32,
    pub z_offset: f32,
    pub edge: EdgeMode,
    pub filter: Filter,
}

impl Settings {
    /// Read the parameters.
    pub fn new(p: &Params, w: &WorldInfo) -> Result<Settings, NodeError> {
        Ok(Settings {
            xform: Xform::new(&p.transform2d("transform")?, w, "transform")?,
            z_scale: p.float32("z_scale")?,
            z_offset: p.float32("z_offset")?,
            edge: EdgeMode::parse(p.choice("edge")?, "edge")?,
            filter: Filter::parse(p.choice("filter")?, "filter")?,
        })
    }

    /// The source grid and the source region of output region `out`.
    pub fn plan(&self, out: Region, w: &WorldInfo) -> (Grid, Region) {
        let mut lod = xform::lod_for_scale(self.xform.min_scale());
        if !self.xform.is_identity() && matches!(self.edge, EdgeMode::Mirror | EdgeMode::Wrap) {
            lod = lod.max(xform::world_lod(w, out.px));
        }
        let grid = Grid::new(w, out.px * f64::from(1u32 << lod));
        let r = xform::source_region(&self.xform, out, &grid, self.edge);
        (grid, r)
    }
}

/// Place `src` (on `grid`) onto `out`. `height` applies the z scale and offset, `clamp01`
/// clamps to 0..1 (masks).
pub fn place(
    s: &Settings,
    src: &Field,
    grid: Grid,
    out: Region,
    kind: FieldKind,
    cancel: &Cancel,
) -> Result<Field, NodeError> {
    let sampler = Sampler::new(src, grid, s.edge, s.filter)?;
    let ch = src.channels.min(kind.channels()).max(1);
    let mut f = Field::new(kind, out);
    if kind == FieldKind::Height {
        f = f.with_unit(src.unit);
    }
    let out_ch = f.channels as usize;
    let [ox, oy] = out.world_px();
    let w = out.w as usize;
    let is_height = kind == FieldKind::Height;
    let is_mask = kind == FieldKind::Mask;
    par::for_rows_mut(&mut f, |rows, vals| {
        if cancel.is_set() {
            return;
        }
        for (j, y) in rows.enumerate() {
            for x in 0..w {
                let q = s
                    .xform
                    .source(pixel_centre(ox + x as i64, oy + i64::from(y), out.px));
                let cov = sampler.coverage(q);
                let o = (j * w + x) * out_ch;
                let t = sampler.taps(q);
                for c in 0..ch {
                    let v = sampler.read(&t, c);
                    vals[o + c as usize] = if is_height {
                        cov * v * s.z_scale + s.z_offset
                    } else if is_mask {
                        (cov * v).clamp(0.0, 1.0)
                    } else {
                        cov * v
                    };
                }
            }
        }
    });
    if cancel.is_set() {
        return Err(NodeError::Cancelled);
    }
    Ok(f)
}

/// The Placement node.
pub struct Placement;

impl Node for Placement {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        match Settings::new(p, w) {
            Ok(s) => {
                let (_, r) = s.plan(out, w);
                InputPlan::Explicit(
                    PORTS
                        .iter()
                        .map(|(id, _)| InputRequest {
                            input: id,
                            region: r,
                            lod: level_of(r.px, out.px),
                        })
                        .collect(),
                )
            }
            // Bad params: eval reports them.
            Err(_) => InputPlan::FromHalo,
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let p = ctx.p().clone();
        eval_with(ctx, &p)
    }
}

/// [`Placement`]'s eval with the parameters `p` (normalised) instead of `ctx.p()`.
pub fn eval_with(ctx: &mut EvalCtx, p: &Params) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let out = ctx.region();
    let s = Settings::new(p, ctx.world())?;
    let (grid, r) = s.plan(out, ctx.world());
    let mut sources: Vec<Option<Arc<Field>>> = Vec::with_capacity(PORTS.len());
    for (id, _) in PORTS {
        sources.push(fetch_opt(ctx, id, r)?);
    }
    let cancel = Cancel::of(ctx);
    for ((id, kind), src) in PORTS.iter().zip(&sources) {
        ctx.cancelled()?;
        let f = match src {
            Some(src) => place(&s, src, grid, out, *kind, &cancel)?,
            None if *kind == FieldKind::Height => {
                // Nothing connected: the z offset alone.
                Field::filled(FieldKind::Height, out, s.z_offset)
            }
            None => Field::new(*kind, out),
        };
        ctx.set(id, f);
    }
    ctx.cancelled()
}

/// The level `n` with `coarse = fine * 2^n` (0 when not a power of two above `fine`).
pub fn level_of(coarse: f64, fine: f64) -> u32 {
    let mut n = 0u32;
    while n < 30 && fine * f64::from(1u32 << n) < coarse * (1.0 - 1e-9) {
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;
    use terrane_core::ctx::MemBackend;
    use terrane_core::node::plan_inputs;
    use terrane_core::params::{ParamValue, Transform2D};

    fn params(t: Transform2D) -> Params {
        Params::defaults(PARAMS).with("transform", ParamValue::Transform2D(t))
    }

    fn rot(deg: f64) -> Transform2D {
        Transform2D {
            rotate_deg: deg,
            ..Transform2D::default()
        }
    }

    fn run(p: &Params, out: Region, w: &WorldInfo, src: impl Fn(DVec2) -> f32) -> Field {
        let plan = plan_inputs(&Placement, p, out, w);
        let r = plan[0].region;
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            src(r.pixel_center(x as i64, y as i64))
        });
        let mut b = MemBackend::new(&SPEC, out)
            .with_world(w.clone())
            .with_params(p)
            .unwrap()
            .fetch_source("height", f)
            .declare_plan(&Placement);
        b.run(&Placement).unwrap();
        b.output_field("height").unwrap().as_ref().clone()
    }

    #[test]
    fn identity_is_a_copy() {
        let w = WorldInfo::default();
        let out = Region::on_grid(16.0, 30, 40, 20, 12);
        let p = params(Transform2D::default());
        let o = run(&p, out, &w, |q| (q.x * 0.01 + q.y * 0.002) as f32);
        for y in 0..out.h {
            for x in 0..out.w {
                let q = out.pixel_center(x as i64, y as i64);
                let want = (q.x * 0.01 + q.y * 0.002) as f32;
                assert!((o.get(x, y, 0).unwrap() - want).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn quarter_turn_moves_east_to_north() {
        let w = WorldInfo::default();
        let c = w.rect.center();
        // a source that rises to the east turns into one that rises to the north
        let out = Region::on_grid(16.0, 500, 500, 24, 24);
        let o = run(&params(rot(90.0)), out, &w, move |q| (q.x - c.x) as f32);
        let a = o.get(10, 5, 0).unwrap();
        let b = o.get(10, 15, 0).unwrap();
        let e = o.get(15, 10, 0).unwrap();
        assert!((b - a - 160.0).abs() < 1e-2, "{a} {b}");
        assert!((e - o.get(5, 10, 0).unwrap()).abs() < 1e-2);
    }

    #[test]
    fn z_scale_offset_and_empty_inputs() {
        let w = WorldInfo::default();
        let out = Region::on_grid(16.0, 0, 0, 8, 8);
        let p = params(Transform2D::default())
            .with("z_scale", ParamValue::Float(2.0))
            .with("z_offset", ParamValue::Float(5.0));
        let o = run(&p, out, &w, |_| 10.0);
        assert!(o.data().iter().all(|v| (*v - 25.0).abs() < 1e-4));
        // nothing connected
        let mut b = MemBackend::new(&SPEC, out)
            .with_params(&p)
            .unwrap()
            .declare_plan(&Placement);
        b.run(&Placement).unwrap();
        assert!(
            b.output_field("height")
                .unwrap()
                .data()
                .iter()
                .all(|v| *v == 5.0)
        );
        assert!(
            b.output_field("color")
                .unwrap()
                .data()
                .iter()
                .all(|v| *v == 0.0)
        );
    }

    #[test]
    fn cut_leaves_the_outside_empty() {
        let w = WorldInfo::default();
        // shift east by half the world: the western half of the output reads beyond the west edge
        let t = Transform2D {
            translate: [8192.0, 0.0],
            ..Transform2D::default()
        };
        let p = params(t).with("edge", ParamValue::Enum("cut".into()));
        let out = Region::on_grid(64.0, 0, 100, 256, 4);
        let o = run(&p, out, &w, |_| 7.0);
        assert_eq!(o.get(10, 1, 0), Some(0.0));
        assert_eq!(o.get(200, 1, 0), Some(7.0));
    }

    #[test]
    fn wrap_repeats_the_world() {
        let w = WorldInfo::default();
        let t = Transform2D {
            translate: [4096.0, 0.0],
            ..Transform2D::default()
        };
        let p = params(t).with("edge", ParamValue::Enum("wrap".into()));
        let out = Region::on_grid(64.0, 0, 10, 256, 2);
        let o = run(&p, out, &w, |q| (q.x / 64.0).floor() as f32);
        // output pixel x reads source pixel (x - 64) mod 256
        assert_eq!(o.get(10, 0, 0), Some(202.0));
        assert_eq!(o.get(100, 0, 0), Some(36.0));
    }

    #[test]
    fn shrinking_reads_a_coarser_level() {
        let w = WorldInfo::default();
        let t = Transform2D {
            scale: [0.25, 0.5],
            ..Transform2D::default()
        };
        let out = Region::on_grid(16.0, 100, 100, 32, 32);
        let plan = plan_inputs(&Placement, &params(t), out, &w);
        assert_eq!(plan.len(), 4);
        assert_eq!(plan[0].lod, 2);
        assert_eq!(plan[0].region.px, 64.0);
        assert!(plan[0].region.w <= 2 * out.w + 8);
    }

    #[test]
    fn levels() {
        assert_eq!(level_of(16.0, 16.0), 0);
        assert_eq!(level_of(64.0, 16.0), 2);
    }

    #[test]
    fn bad_params_are_errors() {
        let w = WorldInfo::default();
        let p = params(Transform2D::default()).with("edge", ParamValue::Enum("x".into()));
        assert!(Settings::new(&p, &w).is_err());
        let out = Region::on_grid(16.0, 0, 0, 4, 4);
        assert_eq!(Placement.input_regions(&p, out, &w), InputPlan::FromHalo);
    }
}
