//! `compose.point_stamp` (Point Stamp): stamps a shape at scattered points or along a path
//! (plan 3.8, package HL9; own design).
//!
//! # Stamps
//!
//! Every stamp is a disc with a centre, a radius and a height. The stamps come from
//!
//! 1. the **Points** input: one stamp per point, radius = *Radius* x point scale, height =
//!    *Height* x point scale (the shape keeps its proportions), turned by the point's yaw;
//! 2. the **Path** input: one stamp every *Spacing* metres along each curve (from its start);
//! 3. when neither is connected, the node's own scatter: the hash-grid priority Poisson scatter
//!    of `terrane_core::ops::scatter` (after the idea of Bridson 2007, "Fast Poisson disk
//!    sampling in arbitrary dimensions", with a minimum distance of *Spacing*).
//!
//! Path and scatter stamps get a scale `1 - size_variation * u` with `u` a hash of the stamp.
//! Points and paths are not region-bound (node contract rule 10): every request sees the whole
//! set and keeps the stamps whose disc reaches its region. The scatter is tile-invariant by its
//! own `5 r` rule; a request scatters over its region grown by the largest stamp radius.
//!
//! # Shapes
//!
//! With `t` = distance / radius (0 at the centre, 1 at the edge), every built-in shape is 0 at
//! `t = 1`:
//!
//! - **Crater**: a parabolic bowl inside the rim at [`CRATER_RIM_T`], a rim [`CRATER_RIM_SHARE`]
//!   of the depth above the ground (Pike 1977, rim height about 0.036 D and depth about 0.196 D
//!   of fresh simple craters), and an ejecta blanket outside the rim whose thickness falls with
//!   `(r / R)^-3` (McGetchin, Settle and Head 1973), cut to 0 at the disc edge. *Height* is the
//!   depth from the rim crest to the floor.
//! - **Cone**: `1 - t`. **Dome**: `1 - t^2`. **Island**: `(1 - t^2)^3` (flat shores, round top).
//! - **Input**: the **Shape** input read in a disc of *Radius* around the *Source* point
//!   (world centre + offset), moved, turned and scaled onto every stamp and faded to 0 over the
//!   outer [`INPUT_FADE_SHARE`] of the disc. The input value is used as is (times the scale).
//!
//! # Blends
//!
//! - **Max**: the highest raise plus the deepest cut of all stamps at a place
//!   (`max(0, s_i) + min(0, s_i)`). Both are order-independent, so any order of the points gives
//!   the same bits, and both are continuous across disc edges.
//! - **Add**: the sum of all stamps, added in a fixed order: by a hash of the stamp centre, then
//!   by its exact values, so the order of the input points does not change the result either.
//!
//! # Locality
//!
//! Pull. The base `height` is read on the request region. The Shape input is read on the source
//! window (the stamp source: *Radius* around the Source point, plus [`SHAPE_MARGIN_PX`]) on a
//! level whose window is at most [`SHAPE_MAX_SIDE_PX`] pixels a side; the window does not depend
//! on the request region, so every tile reads the same pixels.

use crate::common::{Cancel, fetch_opt, metres, number};
use crate::xform::pixel_centre;
use glam::DVec2;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{InputPlan, InputRequest, Node};
use terrane_core::ops::hash::{combine_seeds, fmix, hash, hash_word, to_unit};
use terrane_core::ops::resample::sample_bilinear;
use terrane_core::ops::scatter::{ScatterCfg, scatter};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::paths::{GLOBAL_TOLERANCE_M, PathSet};
use terrane_core::points::PointSet;
use terrane_core::region::Region;
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// Crater: the rim lies at this share of the stamp radius (the ejecta blanket reaches one crater
/// diameter beyond the rim; McGetchin et al. 1973 measure ejecta out to about 2 to 3 rim radii).
pub const CRATER_RIM_T: f32 = 0.5;
/// Crater: rim height above the ground as a share of the rim-to-floor depth (Pike 1977:
/// rim height 0.036 D over rim-to-floor depth 0.196 D gives 0.18).
pub const CRATER_RIM_SHARE: f32 = 0.18;
/// Input shape: the outer share of the disc over which the stamp fades to 0 (a soft edge, so a
/// wired shape never leaves a step at the disc edge).
pub const INPUT_FADE_SHARE: f32 = 0.3;
/// Most pixels a side of the Shape input's source window (a finer request reads a coarser
/// level; detail below `2 radius / 1024` cannot be stamped).
pub const SHAPE_MAX_SIDE_PX: f64 = 1024.0;
/// Extra source pixels around the source window, for the bilinear read.
pub const SHAPE_MARGIN_PX: i64 = 2;
/// Candidates per cell of the own scatter (`ops::scatter`; 4 gives a dense, even field).
pub const SCATTER_CANDIDATES: u32 = 4;
/// Largest point scale the node accepts; points above it (or not positive) are skipped.
pub const MAX_POINT_SCALE: f32 = 10_000.0;
/// Most stamps whose disc may reach one request region.
pub const MAX_STAMPS: usize = 1 << 20;
/// Most path stamps of the whole path set.
pub const MAX_PATH_STAMPS: usize = 1 << 22;
/// Side of a lookup bin in pixels (a pixel tests only the stamps of its bin).
pub const BIN_PX: u32 = 32;
/// Most stamp entries in all bins of one request.
pub const MAX_BIN_ENTRIES: usize = 1 << 25;

/// Salt of the own scatter.
const SALT_SCATTER: u32 = 0x5EA7_0901;
/// Salt of the size of a scatter or path stamp.
const SALT_SIZE: u32 = 0x5EA7_0902;
/// Salt of the yaw of a path stamp.
const SALT_PATH_YAW: u32 = 0x5EA7_0903;
/// Salt of the ordering key of a stamp.
const SALT_ORDER: u32 = 0x5EA7_0904;

/// The shape options (approved names, docs/names.md).
pub static SHAPE_OPTIONS: &[(&str, &str)] = &[
    ("crater", "Crater"),
    ("cone", "Cone"),
    ("dome", "Dome"),
    ("island", "Island"),
    ("input", "Input"),
];

/// The blend options (approved names, docs/names.md).
pub static BLEND_OPTIONS: &[(&str, &str)] = &[("max", "Max"), ("add", "Add")];

const SHAPE_IS_INPUT: Cond = Cond::Is {
    param: "shape",
    value: CondValue::Enum("input"),
};
const SHAPE_IS_BUILT_IN: Cond = Cond::IsNot {
    param: "shape",
    value: CondValue::Enum("input"),
};

pub static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "shape",
        "Shape",
        ParamKind::Enum {
            options: SHAPE_OPTIONS,
            default: "crater",
        },
    )
    .group("Stamp")
    .help(
        "The shape to stamp. Crater is a bowl with a raised rim and a blanket of ejecta. Cone, \
         Dome and Island are hills (Island has flat shores). Input stamps the Shape input, read \
         around the Source point.",
    ),
    ParamSpec::new(
        "blend",
        "Blend",
        ParamKind::Enum {
            options: BLEND_OPTIONS,
            default: "max",
        },
    )
    .group("Stamp")
    .help(
        "How stamps that overlap are joined. Max keeps the highest raise and the deepest cut; \
         the order of the points does not matter. Add sums all stamps.",
    ),
    metres("radius", "Radius", (1.0, 20_000.0), (250.0, 2000.0), 500.0)
        .group("Stamp")
        .help(
            "Radius of a stamp of scale 1, in metres. A point's scale multiplies it. A crater's \
             rim lies at half this radius; its ejecta reaches the full radius. The size of \
             each point multiplies Radius and Height. Points from Plant Cover have sizes in \
             metres, so use very small values with them.",
        )
        .mutation(0.2),
    metres(
        "height",
        "Height",
        (-10_000.0, 10_000.0),
        (-400.0, 400.0),
        150.0,
    )
    .group("Stamp")
    .visible_when(SHAPE_IS_BUILT_IN)
    .help(
        "Height of a stamp of scale 1, in metres: the top of a hill, or the depth from rim \
             to floor of a crater. A point's scale multiplies it. Negative values turn the shape \
             upside down.",
    )
    .mutation(0.2),
    metres(
        "spacing",
        "Spacing",
        (10.0, 100_000.0),
        (600.0, 4000.0),
        1500.0,
    )
    .group("Points")
    .help(
        "Distance between stamps along a path, and the smallest distance between the stamps \
             of the node's own scatter (used when neither Points nor Path is connected).",
    )
    .mutation(0.2),
    number(
        "size_variation",
        "Size variation",
        (0.0, 1.0),
        (0.0, 0.8),
        0.5,
    )
    .group("Points")
    .help(
        "How much smaller path and scatter stamps may be. 0 makes all of them full size; 1 \
             lets some shrink to nothing. Stamps from the Points input use the point scale.",
    )
    .mutation(0.2),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Points")
        .help("Another seed gives other scatter positions and sizes."),
    ParamSpec::new(
        "source",
        "Source",
        ParamKind::Vec2 {
            default: [0.0, 0.0],
        },
    )
    .group("Stamp")
    .visible_when(SHAPE_IS_INPUT)
    .help(
        "Centre of the part of the Shape input that is stamped, in metres from the world \
         centre. The stamp copies the Shape input within one Radius of this point.",
    ),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Stamps a shape at many points: craters, cones, domes, islands or any height you \
           connect to Shape. The points come from the Points input, from a Path (one stamp every \
           Spacing metres), or, when neither is connected, from the node's own even scatter. \
           Point scale sets the size and height of each stamp.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height).optional(),
        InputSpec::new("points", "Points", PortKind::Points).optional(),
        InputSpec::new("path", "Path", PortKind::Path).optional(),
        InputSpec::new("shape", "Shape", PortKind::Height)
            .optional()
            .combine(Combine::Max),
    ],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Pull,
    maskable: true,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 60.0,
        mem_layers: 2,
    },
    ..NodeSpec::new("compose.point_stamp", "Point Stamp", "Compose")
};

/// The shape of a stamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Crater,
    Cone,
    Dome,
    Island,
    Input,
}

impl Shape {
    /// The shape of option `id`.
    pub fn parse(id: &str) -> Result<Shape, NodeError> {
        Ok(match id {
            "crater" => Shape::Crater,
            "cone" => Shape::Cone,
            "dome" => Shape::Dome,
            "island" => Shape::Island,
            "input" => Shape::Input,
            other => {
                return Err(NodeError::bad_param(
                    "shape",
                    format!("Point Stamp: unknown shape `{other}`; pick one from the list"),
                ));
            }
        })
    }
}

/// How overlapping stamps are joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Max,
    Add,
}

impl Blend {
    /// The blend of option `id`.
    pub fn parse(id: &str) -> Result<Blend, NodeError> {
        match id {
            "max" => Ok(Blend::Max),
            "add" => Ok(Blend::Add),
            other => Err(NodeError::bad_param(
                "blend",
                format!("Point Stamp: unknown blend `{other}`; pick Max or Add"),
            )),
        }
    }
}

/// The settings of one Point Stamp, read once from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub shape: Shape,
    pub blend: Blend,
    pub radius_m: f64,
    pub height_m: f32,
    pub spacing_m: f64,
    pub size_variation: f32,
    /// The node's own seed parameter (combined with the graph seed in eval).
    pub seed: u64,
    /// Source point of the Input shape, metres from the world centre.
    pub source_offset: DVec2,
}

impl Settings {
    /// Read the (normalised) parameters.
    pub fn from_params(p: &Params) -> Result<Settings, NodeError> {
        Ok(Settings {
            shape: Shape::parse(p.choice("shape")?)?,
            blend: Blend::parse(p.choice("blend")?)?,
            radius_m: p.float("radius")?,
            height_m: p.float32("height")?,
            spacing_m: p.float("spacing")?,
            size_variation: p.float32("size_variation")?,
            seed: p.seed("seed")?,
            source_offset: p.vec2("source")?,
        })
    }

    /// The source point of the Input shape in world metres.
    pub fn source_centre(&self, w: &WorldInfo) -> DVec2 {
        w.rect.center() + self.source_offset
    }

    /// The level and region on which the Shape input is read for requests of pixel size
    /// `out_px`: the source window of one radius around the source point.
    pub fn shape_window(&self, out_px: f64, w: &WorldInfo) -> (u32, Region) {
        let mut lod = 0u32;
        while lod < 30
            && 2.0 * self.radius_m / (out_px * f64::from(1u32 << lod)) > SHAPE_MAX_SIDE_PX
        {
            lod += 1;
        }
        let px = out_px * f64::from(1u32 << lod);
        let c = self.source_centre(w);
        let x0 = ((c.x - self.radius_m) / px).floor() as i64 - SHAPE_MARGIN_PX;
        let y0 = ((c.y - self.radius_m) / px).floor() as i64 - SHAPE_MARGIN_PX;
        let x1 = ((c.x + self.radius_m) / px).ceil() as i64 + SHAPE_MARGIN_PX;
        let y1 = ((c.y + self.radius_m) / px).ceil() as i64 + SHAPE_MARGIN_PX;
        let region = Region::on_grid(px, x0, y0, (x1 - x0) as u32, (y1 - y0) as u32);
        (lod, region)
    }
}

/// One stamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp {
    pub centre: DVec2,
    pub radius_m: f64,
    /// Height of a built-in shape (*Height* x scale); for Input the scale.
    pub height_m: f32,
    /// The point scale (Input shape: source distances are divided by it).
    pub scale: f32,
    /// Turn in degrees (Input shape only).
    pub yaw_deg: f32,
}

impl Stamp {
    /// The fixed sort key: a hash of the centre, then the exact values. Depends only on the
    /// stamp, never on where it came from or in which order.
    fn order_key(&self) -> (u32, [u64; 5]) {
        let bits = [
            self.centre.x.to_bits(),
            self.centre.y.to_bits(),
            self.radius_m.to_bits(),
            u64::from(self.height_m.to_bits()) << 32 | u64::from(self.scale.to_bits()),
            u64::from(self.yaw_deg.to_bits()),
        ];
        let words = [
            bits[0] as u32,
            (bits[0] >> 32) as u32,
            bits[1] as u32,
            (bits[1] >> 32) as u32,
        ];
        let h = words
            .iter()
            .fold(SALT_ORDER, |h, w| hash_word(h ^ fmix(*w)));
        (h, bits)
    }
}

/// The Point Stamp node.
pub struct PointStamp;

impl Node for PointStamp {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        let Ok(s) = Settings::from_params(p) else {
            // Bad params: eval reports them.
            return InputPlan::FromHalo;
        };
        let (shape_lod, shape_region) = if s.shape == Shape::Input {
            s.shape_window(out.px, w)
        } else {
            // Not read: one pixel keeps the upstream work negligible.
            let [ix, iy] = out.world_px();
            (0, Region::on_grid(out.px, ix, iy, 1, 1))
        };
        let at_out = |input| InputRequest {
            input,
            region: out,
            lod: 0,
        };
        InputPlan::Explicit(vec![
            at_out("height"),
            at_out("points"),
            at_out("path"),
            InputRequest {
                input: "shape",
                region: shape_region,
                lod: shape_lod,
            },
        ])
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let p = ctx.p().clone();
        eval_with(ctx, &p)
    }
}

/// [`PointStamp`]'s eval with the parameters `p` (normalised) instead of `ctx.p()`.
pub fn eval_with(ctx: &mut EvalCtx, p: &Params) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let out = ctx.region();
    let s = Settings::from_params(p)?;
    let seed = combine_seeds(ctx.seed(), s.seed);
    let base = fetch_opt(ctx, "height", out)?;
    let shape = match s.shape {
        Shape::Input => {
            let (_, r) = s.shape_window(out.px, ctx.world());
            let shape = fetch_opt(ctx, "shape", r)?;
            if shape.is_none() {
                ctx.warn("Shape is Input, but nothing is connected to Shape.".into());
            }
            shape
        }
        _ => None,
    };
    let mut stamps = Vec::new();
    let points = ctx.points("points").cloned();
    let paths = ctx.paths("path").cloned();
    if let Some(pts) = &points {
        stamps.extend(point_stamps(&s, pts, &out)?);
    }
    if let Some(ps) = &paths {
        stamps.extend(path_stamps(&s, ps, seed, &out)?);
    }
    if points.is_none() && paths.is_none() {
        stamps = scatter_stamps(&s, seed, &out)?;
    }
    ctx.cancelled()?;
    stamps.sort_by_key(Stamp::order_key);
    ctx.stat("stamps", stamps.len() as f64);
    let source = Source {
        field: shape.as_deref(),
        centre: s.source_centre(ctx.world()),
    };
    let f = render(&s, &stamps, &source, base.as_deref(), out, &Cancel::of(ctx))?;
    ctx.set("height", f);
    ctx.cancelled()
}

/// The Shape input of an Input stamp and its source point.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub field: Option<&'a Field>,
    pub centre: DVec2,
}

/// Profile of a built-in shape at `t` = distance / radius in `[0, 1]` (0 at the centre). Every
/// shape is 0 at `t = 1`; Input has no profile (0).
pub fn profile(shape: Shape, t: f32) -> f32 {
    match shape {
        Shape::Crater => crater(t),
        Shape::Cone => 1.0 - t,
        Shape::Dome => 1.0 - t * t,
        Shape::Island => fmath::powi(1.0 - t * t, 3),
        Shape::Input => 0.0,
    }
}

/// The crater profile: bowl from `CRATER_RIM_SHARE - 1` at the centre up to the rim crest at
/// `CRATER_RIM_SHARE` (rim at `t = CRATER_RIM_T`), then the `(r / R)^-3` ejecta blanket down to
/// 0 at `t = 1`.
pub fn crater(t: f32) -> f32 {
    if t < CRATER_RIM_T {
        let s = t / CRATER_RIM_T;
        CRATER_RIM_SHARE - 1.0 + s * s
    } else {
        let edge = fmath::powi(CRATER_RIM_T, 3);
        let k = fmath::powi(CRATER_RIM_T / t.max(CRATER_RIM_T), 3);
        CRATER_RIM_SHARE * (k - edge) / (1.0 - edge)
    }
}

/// The stamps of the Points input whose disc reaches `out`.
pub fn point_stamps(s: &Settings, pts: &PointSet, out: &Region) -> Result<Vec<Stamp>, NodeError> {
    let mut v = Vec::new();
    for i in 0..pts.len() {
        let Some(p) = pts.get(i) else { break };
        if !(p.scale > 0.0 && p.scale <= MAX_POINT_SCALE) || !p.yaw.is_finite() {
            continue;
        }
        let st = Stamp {
            centre: DVec2::new(p.pos[0], p.pos[1]),
            radius_m: s.radius_m * f64::from(p.scale),
            height_m: s.height_m * p.scale,
            scale: p.scale,
            yaw_deg: p.yaw,
        };
        push_if_reaching(&mut v, st, out)?;
    }
    Ok(v)
}

/// The stamps along every curve of `paths` (one every `spacing` metres from the start of the
/// curve) whose disc reaches `out`.
pub fn path_stamps(
    s: &Settings,
    paths: &PathSet,
    seed: u64,
    out: &Region,
) -> Result<Vec<Stamp>, NodeError> {
    let mut v = Vec::new();
    let mut made = 0usize;
    for (curve_index, curve) in paths.paths.iter().enumerate() {
        let line = curve.flatten(GLOBAL_TOLERANCE_M);
        for (step, centre) in along(&line, s.spacing_m, curve.closed).enumerate() {
            made += 1;
            if made > MAX_PATH_STAMPS {
                return Err(NodeError::bad_param(
                    "spacing",
                    format!(
                        "Point Stamp: the path needs more than {MAX_PATH_STAMPS} stamps; raise \
                         Spacing"
                    ),
                ));
            }
            let (ix, iy) = (curve_index as i64, step as i64);
            let u = to_unit(hash(seed, SALT_SIZE, ix, iy, 0));
            let yaw = to_unit(hash(seed, SALT_PATH_YAW, ix, iy, 0)) * 360.0;
            push_if_reaching(&mut v, sized(s, centre, u, yaw), out)?;
        }
    }
    Ok(v)
}

/// The stamps of the node's own scatter whose disc reaches `out`.
pub fn scatter_stamps(s: &Settings, seed: u64, out: &Region) -> Result<Vec<Stamp>, NodeError> {
    let cfg = ScatterCfg::new(seed, SALT_SCATTER, s.spacing_m, SCATTER_CANDIDATES)
        .map_err(|_| spacing_error())?;
    // Scatter stamps are at most full size, so a disc reaching `out` has its centre within one
    // radius (plus a pixel for rounding) of it.
    let grow = (s.radius_m / out.px).ceil().min(f64::from(u32::MAX / 4)) as u32 + 1;
    let area = out.expand_px(grow);
    let points = scatter(&cfg, &area, |_| 1.0).map_err(|_| spacing_error())?;
    let mut v = Vec::new();
    for sp in points {
        let u = to_unit(fmix(sp.id ^ SALT_SIZE));
        let yaw = sp.yaw().to_degrees();
        let [x, y] = sp.pos_m();
        push_if_reaching(&mut v, sized(s, DVec2::new(x, y), u, yaw), out)?;
    }
    Ok(v)
}

/// Draws the stamps onto the base height (0 without one) on `out`.
pub fn render(
    s: &Settings,
    stamps: &[Stamp],
    source: &Source,
    base: Option<&Field>,
    out: Region,
    cancel: &Cancel,
) -> Result<Field, NodeError> {
    let bins = Bins::new(stamps, &out)?;
    let mut f = match base {
        Some(b) => Field::new(FieldKind::Height, out).with_unit(b.unit),
        None => Field::new(FieldKind::Height, out),
    };
    let [ox, oy] = out.world_px();
    let w = out.w as usize;
    par::for_rows_mut(&mut f, |rows, vals| {
        if cancel.is_set() {
            return;
        }
        for (j, y) in rows.enumerate() {
            for x in 0..w {
                let q = pixel_centre(ox + x as i64, oy + i64::from(y), out.px);
                let near = bins.at(x as u32, y);
                let delta = blend_at(s, stamps, near, source, q);
                let under = base.map_or(0.0, |b| b.data()[y as usize * w + x]);
                vals[j * w + x] = under + delta;
            }
        }
    });
    if cancel.is_set() {
        return Err(NodeError::Cancelled);
    }
    Ok(f)
}

/// The joined change of height of the stamps `near` (indices into `stamps`, in key order) at
/// world point `q`.
fn blend_at(s: &Settings, stamps: &[Stamp], near: &[u32], source: &Source, q: DVec2) -> f32 {
    let mut raise = 0.0f32;
    let mut cut = 0.0f32;
    let mut sum = 0.0f32;
    for &i in near {
        let st = &stamps[i as usize];
        let Some(v) = stamp_value(s, st, source, q) else {
            continue;
        };
        match s.blend {
            // Strict comparisons: +0 is never replaced by -0, so the result has the same bits
            // for any order.
            Blend::Max => {
                if v > raise {
                    raise = v;
                }
                if v < cut {
                    cut = v;
                }
            }
            Blend::Add => sum += v,
        }
    }
    match s.blend {
        Blend::Max => raise + cut,
        Blend::Add => sum,
    }
}

/// The value of stamp `st` at `q`, `None` outside its disc (or for a non-finite Shape sample).
fn stamp_value(s: &Settings, st: &Stamp, source: &Source, q: DVec2) -> Option<f32> {
    let d = q - st.centre;
    let d2 = d.length_squared();
    let r2 = st.radius_m * st.radius_m;
    if d2 >= r2 {
        return None;
    }
    let t = (d2.sqrt() / st.radius_m) as f32;
    let v = match s.shape {
        Shape::Input => input_value(st, source, d, t)?,
        shape => st.height_m * profile(shape, t),
    };
    v.is_finite().then_some(v)
}

/// The Input shape: the Shape input at the source point plus the offset `d` turned back by the
/// stamp's yaw and divided by its scale, times the scale and the edge fade.
fn input_value(st: &Stamp, source: &Source, d: DVec2, t: f32) -> Option<f32> {
    let field = source.field?;
    let (sin, cos) = fmath::sin_cos64(fmath::to_radians64(f64::from(st.yaw_deg)));
    let local = DVec2::new(cos * d.x + sin * d.y, -sin * d.x + cos * d.y) / f64::from(st.scale);
    let h = sample_bilinear(field, source.centre + local, 0);
    let fade = 1.0 - fmath::smoothstep(1.0 - INPUT_FADE_SHARE, 1.0, t);
    Some(h * st.scale * fade)
}

/// A path or scatter stamp at `centre` with the size hash `u` in `[0, 1)` and the yaw.
fn sized(s: &Settings, centre: DVec2, u: f32, yaw_deg: f32) -> Stamp {
    let scale = 1.0 - s.size_variation * u;
    Stamp {
        centre,
        radius_m: s.radius_m * f64::from(scale),
        height_m: s.height_m * scale,
        scale,
        yaw_deg,
    }
}

/// Adds `st` to `v` if its disc reaches `out` and it is not degenerate.
fn push_if_reaching(v: &mut Vec<Stamp>, st: Stamp, out: &Region) -> Result<(), NodeError> {
    let finite = st.centre.is_finite() && st.radius_m.is_finite() && st.height_m.is_finite();
    if !(finite && st.radius_m > 0.0 && st.scale > 0.0) || !reaches(&st, out) {
        return Ok(());
    }
    if v.len() >= MAX_STAMPS {
        return Err(NodeError::bad_param(
            "radius",
            format!(
                "Point Stamp: more than {MAX_STAMPS} stamps reach this area; raise Spacing or \
                 lower Radius"
            ),
        ));
    }
    v.push(st);
    Ok(())
}

/// True if the disc of `st` reaches the rectangle of `out`.
fn reaches(st: &Stamp, out: &Region) -> bool {
    let r = out.rect();
    let nearest = st.centre.clamp(r.min, r.max);
    nearest.distance_squared(st.centre) < st.radius_m * st.radius_m
}

/// Points every `spacing` metres along the polyline `line`, from its start. A closed line does
/// not repeat its start at the end.
fn along(line: &[DVec2], spacing: f64, closed: bool) -> impl Iterator<Item = DVec2> + '_ {
    let total: f64 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut segment = 0usize;
    let mut walked = 0.0f64;
    let mut step = 0u64;
    core::iter::from_fn(move || {
        let at = step as f64 * spacing;
        let past_end = if closed { at >= total } else { at > total };
        if line.is_empty() || past_end || !spacing.is_finite() || spacing <= 0.0 {
            return None;
        }
        step += 1;
        while segment + 1 < line.len() {
            let len = line[segment].distance(line[segment + 1]);
            if at <= walked + len {
                let f = if len > 0.0 { (at - walked) / len } else { 0.0 };
                return Some(line[segment].lerp(line[segment + 1], f));
            }
            walked += len;
            segment += 1;
        }
        Some(line[line.len() - 1])
    })
}

fn spacing_error() -> NodeError {
    NodeError::bad_param(
        "spacing",
        "Point Stamp: the scatter needs too many cells for this area; raise Spacing",
    )
}

/// The stamps that may reach each [`BIN_PX`] square of a region, in stamp (key) order.
struct Bins {
    cols: u32,
    lists: Vec<Vec<u32>>,
}

impl Bins {
    fn new(stamps: &[Stamp], out: &Region) -> Result<Bins, NodeError> {
        let cols = out.w.div_ceil(BIN_PX).max(1);
        let rows = out.h.div_ceil(BIN_PX).max(1);
        let mut lists = vec![Vec::new(); cols as usize * rows as usize];
        let mut entries = 0usize;
        let side_m = f64::from(BIN_PX) * out.px;
        for (i, st) in stamps.iter().enumerate() {
            let lo = (st.centre - st.radius_m - out.origin) / side_m;
            let hi = (st.centre + st.radius_m - out.origin) / side_m;
            let span = |a: f64, b: f64, n: u32| {
                let first = a.floor().clamp(0.0, f64::from(n - 1)) as u32;
                let last = b.floor().clamp(0.0, f64::from(n - 1)) as u32;
                first..=last
            };
            for by in span(lo.y, hi.y, rows) {
                for bx in span(lo.x, hi.x, cols) {
                    lists[(by * cols + bx) as usize].push(i as u32);
                    entries += 1;
                }
            }
            if entries > MAX_BIN_ENTRIES {
                return Err(NodeError::bad_param(
                    "radius",
                    "Point Stamp: too many large stamps overlap this area; lower Radius or \
                     raise Spacing",
                ));
            }
        }
        Ok(Bins { cols, lists })
    }

    /// The stamps of the bin holding pixel `(x, y)` of the region.
    fn at(&self, x: u32, y: u32) -> &[u32] {
        &self.lists[((y / BIN_PX) * self.cols + x / BIN_PX) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::node::plan_inputs;
    use terrane_core::params::ParamValue;
    use terrane_core::paths::{Knot, PathCurve};
    use terrane_core::points::Point;

    fn params(shape: &str, blend: &str) -> Params {
        Params::defaults(PARAMS)
            .with("shape", ParamValue::Enum(shape.into()))
            .with("blend", ParamValue::Enum(blend.into()))
    }

    /// Runs the node on `out` with the given points (and a flat base of 100 m).
    fn run_points(p: &Params, out: Region, pts: Option<PointSet>) -> Field {
        let mut b = MemBackend::new(&SPEC, out)
            .with_params(p)
            .unwrap()
            .fetch_source("height", Field::filled(FieldKind::Height, out, 100.0))
            .declare_plan(&PointStamp);
        if let Some(pts) = pts {
            b = b.input("points", pts);
        }
        b.run(&PointStamp).unwrap();
        b.output_field("height").unwrap().as_ref().clone()
    }

    fn some_points() -> PointSet {
        (0..40)
            .map(|i| {
                let mut p = Point::at([
                    500.0 + f64::from(i % 7) * 410.0 + f64::from(i) * 13.0,
                    600.0 + f64::from(i / 7) * 380.0,
                ]);
                p.scale = 0.6 + (i % 5) as f32 * 0.2;
                p.yaw = (i * 37 % 360) as f32;
                p
            })
            .collect()
    }

    #[test]
    fn crater_has_a_floor_a_rim_and_a_quiet_edge() {
        assert!((crater(0.0) - (CRATER_RIM_SHARE - 1.0)).abs() < 1e-6);
        assert!((crater(CRATER_RIM_T) - CRATER_RIM_SHARE).abs() < 1e-6);
        assert!(crater(1.0).abs() < 1e-6);
        assert!(crater(0.75) > 0.0 && crater(0.75) < CRATER_RIM_SHARE);
        // continuous at the rim
        assert!((crater(CRATER_RIM_T - 1e-4) - crater(CRATER_RIM_T + 1e-4)).abs() < 1e-3);
    }

    #[test]
    fn every_built_in_shape_ends_at_zero() {
        for shape in [Shape::Crater, Shape::Cone, Shape::Dome, Shape::Island] {
            assert!(profile(shape, 1.0).abs() < 1e-6, "{shape:?}");
        }
        assert_eq!(profile(Shape::Cone, 0.0), 1.0);
        assert_eq!(profile(Shape::Island, 0.0), 1.0);
        assert!(profile(Shape::Island, 0.8) < profile(Shape::Dome, 0.8));
    }

    #[test]
    fn max_blend_gives_the_same_bits_for_any_point_order() {
        let out = Region::on_grid(16.0, 0, 0, 256, 192);
        let pts = some_points();
        let mut reversed = PointSet::default();
        for i in (0..pts.len()).rev() {
            reversed.push(pts.get(i).unwrap());
        }
        for shape in ["crater", "cone", "island"] {
            let p = params(shape, "max");
            let a = run_points(&p, out, Some(pts.clone()));
            let b = run_points(&p, out, Some(reversed.clone()));
            assert!(a.bits_eq(&b), "{shape}");
        }
    }

    #[test]
    fn add_blend_is_independent_of_point_order_too() {
        let out = Region::on_grid(16.0, 0, 0, 256, 192);
        let pts = some_points();
        let mut shuffled = PointSet::default();
        for i in 0..pts.len() {
            shuffled.push(pts.get((i * 17) % pts.len()).unwrap());
        }
        let p = params("dome", "add");
        let a = run_points(&p, out, Some(pts));
        let b = run_points(&p, out, Some(shuffled));
        assert!(a.bits_eq(&b));
    }

    #[test]
    fn one_cone_rises_to_its_height_above_the_base() {
        let out = Region::on_grid(10.0, 0, 0, 100, 100);
        let pts: PointSet = [Point::at([505.0, 505.0])].into_iter().collect();
        let p = params("cone", "max");
        let f = run_points(&p, out, Some(pts));
        assert!((f.get(50, 50, 0).unwrap() - 250.0).abs() < 1.0);
        assert_eq!(
            f.get(0, 0, 0),
            Some(100.0),
            "outside the disc the base stays"
        );
    }

    #[test]
    fn overlapping_craters_keep_the_deepest_cut_with_max() {
        let out = Region::on_grid(10.0, 0, 0, 100, 100);
        let one: PointSet = [Point::at([505.0, 505.0])].into_iter().collect();
        let two: PointSet = [Point::at([505.0, 505.0]), Point::at([555.0, 505.0])]
            .into_iter()
            .collect();
        let p = params("crater", "max");
        let a = run_points(&p, out, Some(one));
        let b = run_points(&p, out, Some(two));
        assert!(b.get(50, 50, 0).unwrap() <= a.get(50, 50, 0).unwrap());
        let floor = 100.0 + 150.0 * (CRATER_RIM_SHARE - 1.0);
        assert!((a.get(50, 50, 0).unwrap() - floor).abs() < 1.0);
    }

    #[test]
    fn own_scatter_is_tile_invariant() {
        let p = params("island", "max");
        let whole = Region::on_grid(32.0, 0, 0, 256, 256);
        let f = run_points(&p, whole, None);
        assert!(f.data().iter().any(|v| *v > 150.0), "some islands");
        for (x, y) in [(0u32, 0u32), (100, 37), (190, 201)] {
            let tile = Region::on_grid(32.0, i64::from(x), i64::from(y), 41, 29);
            let t = run_points(&p, tile, None);
            for ty in 0..tile.h {
                for tx in 0..tile.w {
                    assert_eq!(
                        t.get(tx, ty, 0).map(f32::to_bits),
                        f.get(x + tx, y + ty, 0).map(f32::to_bits)
                    );
                }
            }
        }
    }

    #[test]
    fn a_path_gets_one_stamp_every_spacing() {
        let s = Settings::from_params(&params("dome", "max")).unwrap();
        let line = [DVec2::ZERO, DVec2::new(1000.0, 0.0)];
        let got: Vec<DVec2> = along(&line, 250.0, false).collect();
        assert_eq!(got.len(), 5);
        assert_eq!(got[4], DVec2::new(1000.0, 0.0));
        let closed = [
            DVec2::ZERO,
            DVec2::new(100.0, 0.0),
            DVec2::new(100.0, 100.0),
            DVec2::ZERO,
        ];
        assert_eq!(along(&closed, 100.0, true).count(), 4);
        let paths = PathSet {
            paths: vec![PathCurve {
                knots: vec![
                    Knot::at(DVec2::new(0.0, 0.0)),
                    Knot::at(DVec2::new(6000.0, 0.0)),
                ],
                ..PathCurve::default()
            }],
        };
        let out = Region::on_grid(16.0, 0, -32, 400, 64);
        let st = path_stamps(&s, &paths, 1, &out).unwrap();
        assert_eq!(st.len(), 5, "every 1500 m over 6000 m");
    }

    #[test]
    fn input_shape_copies_the_source_around_each_point() {
        let w = WorldInfo::default();
        let out = Region::on_grid(16.0, 0, 0, 64, 64);
        let p = params("input", "max").with("radius", ParamValue::Float(200.0));
        let plan = plan_inputs(&PointStamp, &p, out, &w);
        let shape = plan.iter().find(|q| q.input == "shape").unwrap();
        // a plateau of 40 m at the source
        let src = Field::filled(FieldKind::Height, shape.region, 40.0);
        let pts: PointSet = [Point::at([520.0, 520.0])].into_iter().collect();
        let mut b = MemBackend::new(&SPEC, out)
            .with_params(&p)
            .unwrap()
            .fetch_source("shape", src)
            .input("points", pts)
            .declare_plan(&PointStamp);
        b.run(&PointStamp).unwrap();
        let f = b.output_field("height").unwrap();
        assert!((f.get(32, 32, 0).unwrap() - 40.0).abs() < 1e-3, "centre");
        assert_eq!(f.get(0, 0, 0), Some(0.0), "no base, outside the disc");
    }

    #[test]
    fn the_shape_window_does_not_depend_on_the_request() {
        let w = WorldInfo::default();
        let p = params("input", "max");
        let a = plan_inputs(&PointStamp, &p, Region::on_grid(8.0, 0, 0, 30, 30), &w);
        let b = plan_inputs(&PointStamp, &p, Region::on_grid(8.0, 900, 77, 64, 12), &w);
        let pick = |v: &[InputRequest]| v.iter().find(|q| q.input == "shape").cloned().unwrap();
        assert_eq!(pick(&a), pick(&b));
        // a fine request reads a coarser level
        let fine = plan_inputs(&PointStamp, &p, Region::on_grid(0.0625, 0, 0, 8, 8), &w);
        let s = pick(&fine);
        assert!(s.lod > 0 && f64::from(s.region.w) <= SHAPE_MAX_SIDE_PX + 8.0);
    }

    #[test]
    fn bad_options_are_clear_errors() {
        assert!(Shape::parse("blob").is_err());
        assert!(Blend::parse("min").is_err());
        let p = params("blob", "max");
        let out = Region::on_grid(16.0, 0, 0, 4, 4);
        assert_eq!(
            PointStamp.input_regions(&p, out, &WorldInfo::default()),
            InputPlan::FromHalo
        );
    }

    #[test]
    fn degenerate_points_are_skipped() {
        let out = Region::on_grid(10.0, 0, 0, 20, 20);
        let mut bad = Point::at([100.0, 100.0]);
        bad.scale = f32::NAN;
        let mut huge = Point::at([100.0, 100.0]);
        huge.scale = 1e9;
        let pts: PointSet = [bad, huge, Point::at([f64::NAN, 0.0])]
            .into_iter()
            .collect();
        let s = Settings::from_params(&params("cone", "max")).unwrap();
        assert!(point_stamps(&s, &pts, &out).unwrap().is_empty());
    }
}
