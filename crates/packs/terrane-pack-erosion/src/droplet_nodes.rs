//! Debris Settle and Rill Lines: Halo nodes on the batched droplets ([`crate::droplets`]).
//!
//! Both are detail nodes (`detail: true`): a droplet takes one-pixel steps, so the result
//! belongs to the request resolution. The halo is the droplet reach ([`droplets::halo_px`],
//! at most about 430 px with the largest steps and rounds). Above [`DETAIL_MAX_PX`] metres per
//! pixel the droplets are finer than a pixel and the nodes pass the height through (halo 0);
//! so the evaluator can always fall back to a coarser grid when a halo is above its cap.
//!
//! - **Debris Settle**: droplets that move only the loose layer (the `loose` input, or a
//!   uniform `depth`). Out `height` (bedrock plus the new loose layer), `debris` (the loose
//!   depth after) and `soil_flow` (where loose material travelled).
//! - **Rill Lines**: droplets with deposition off. Out `height` (cut by the rills), `mask`
//!   (path density) and `flow_dir` (the mean droplet direction).

use crate::common::{
    Cancel, crop_vec, depth_on, field_of, finite_copy, input, int, metres, number, soft_mask,
};
use crate::droplets::{self, DropCfg};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::ops::hash;
use terrane_core::params::{ParamKind, ParamSpec, Params, StartValue};
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Largest steps and rounds: the halo stays below the evaluator's cap of 512 px.
const MAX_STEPS: i64 = 32;
const MAX_ROUNDS: i64 = 3;
/// Pixel size (m) above which the droplets are finer than a pixel: the nodes pass the height
/// through (halo 0), so the evaluator can always run them at a coarser grid.
pub const DETAIL_MAX_PX: f64 = 64.0;

const SEED: ParamSpec =
    ParamSpec::new("seed", "Seed", ParamKind::Seed).help("Changes where the droplets start.");

static SETTLE_PARAMS: &[ParamSpec] = &[
    metres("depth", "Loose depth", (0.0, 100.0), (0.1, 5.0), 1.0)
        .help("Depth of loose material everywhere when the loose input is not connected."),
    number("spacing", "Spacing", (1.0, 16.0), (1.5, 6.0), 2.5)
        .help("Mean distance between droplet starts in pixels. Smaller is denser."),
    int("steps", "Steps", 4, MAX_STEPS, 24).help("How far one droplet travels, in pixels."),
    int("rounds", "Rounds", 1, MAX_ROUNDS, 2)
        .help("Rounds of droplets. Each round sees the last one's result."),
    number("pickup", "Pickup", (0.0, 1.0), (0.05, 0.8), 0.3)
        .help("How fast droplets pick up loose material.")
        .mutation(0.3),
    number("drop", "Drop", (0.01, 1.0), (0.05, 0.8), 0.3)
        .help("How fast droplets drop their load where they slow down.")
        .mutation(0.3),
    number("inertia", "Inertia", (0.0, 0.95), (0.0, 0.8), 0.4)
        .help("How straight droplets run. 0 follows every bump."),
    SEED,
];

static RILL_PARAMS: &[ParamSpec] = &[
    number("strength", "Strength", (0.0, 4.0), (0.1, 2.0), 1.0)
        .help("How deep the rills cut. Above 1, only the largest possible depth grows, so gentle ground changes little.")
        .mutation(0.3),
    // The default is the rule of every version up to 1.1.3, so an old project keeps its bits.
    ParamSpec::new(
        "depth",
        "Rill depth",
        ParamKind::Enum {
            options: &[("pixel", "By pixel"), ("metres", "In metres")],
            default: "pixel",
        },
    )
    .help("By pixel: large pixels give deeper rills. In metres: the depth changes much less with the pixel size, so a preview is nearer to the build.")
    .start(StartValue::Enum("metres")),
    number("spacing", "Spacing", (1.0, 16.0), (1.5, 6.0), 2.0)
        .help("Mean distance between droplet starts in pixels. Smaller is denser."),
    int("steps", "Steps", 4, MAX_STEPS, 32).help("How far one droplet travels, in pixels."),
    int("rounds", "Rounds", 1, MAX_ROUNDS, 2)
        .help("Rounds of droplets. Each round sees the last one's result."),
    number("inertia", "Inertia", (0.0, 0.95), (0.0, 0.8), 0.5)
        .help("How straight the rills run. 0 follows every bump."),
    SEED,
];

pub static SETTLE_SPEC: NodeSpec = NodeSpec {
    help: "Water droplets wash loose material down the slopes and drop it where they slow. \
           The rock below does not change.",
    params: SETTLE_PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("loose", "Loose", PortKind::Height)
            .optional()
            .combine(Combine::Add),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("debris", "Debris", PortKind::Height),
        OutputSpec::new("soil_flow", "Soil flow", PortKind::Mask),
    ],
    locality: Locality::Halo,
    primary: Some(("height", "height")),
    detail: true,
    cost: NodeCost {
        ns_per_px: 16_000.0,
        mem_layers: 6,
    },
    // Volume rule: the Output-adjust group (HL18) would break it.
    output_adjust: false,
    ..NodeSpec::new("erosion.debris_settle", "Debris Settle", "erosion")
};

pub static RILL_SPEC: NodeSpec = NodeSpec {
    help: "Water droplets cut thin rills down the slopes. Nothing is deposited. Large pixels \
           give deeper rills, so a preview and a build can differ.",
    params: RILL_PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("mask", "Rill mask", PortKind::Mask),
        OutputSpec::new("flow_dir", "Flow direction", PortKind::Vector2),
    ],
    locality: Locality::Halo,
    primary: Some(("height", "height")),
    detail: true,
    cost: NodeCost {
        ns_per_px: 22_000.0,
        mem_layers: 6,
    },
    ..NodeSpec::new("erosion.rill_lines", "Rill Lines", "erosion")
};

fn steps_rounds(p: &Params, steps_default: u32) -> (u32, u32) {
    let steps = p
        .int("steps")
        .map_or(steps_default, |v| v.clamp(4, MAX_STEPS) as u32);
    let rounds = p.int("rounds").map_or(2, |v| v.clamp(1, MAX_ROUNDS) as u32);
    (steps, rounds)
}

/// Brush radius of Debris Settle in pixels.
const SETTLE_BRUSH: f32 = 2.0;
/// Brush radius of Rill Lines in pixels.
const RILL_BRUSH: f32 = 1.5;

/// Droplet settings of Debris Settle.
pub fn settle_cfg(p: &Params, node_seed: u64) -> Result<DropCfg, NodeError> {
    let (steps, rounds) = steps_rounds(p, 24);
    Ok(DropCfg {
        spacing: p.float32("spacing")?.clamp(1.0, 16.0),
        steps,
        rounds,
        inertia: p.float32("inertia")?.clamp(0.0, 0.95),
        capacity: 0.5,
        erode: p.float32("pickup")?.clamp(0.0, 1.0),
        deposit: p.float32("drop")?.clamp(0.01, 1.0),
        evaporate: 0.02,
        min_slope: 0.01,
        max_cut: 1.0,
        brush: SETTLE_BRUSH,
        loose_only: true,
        seed: hash::combine_seeds(node_seed, p.seed("seed")?),
    })
}

/// Pixel size (m) at which both choices of Rill depth give the same rills.
pub const RILL_DEPTH_PX: f64 = 4.0;

/// Droplet settings of Rill Lines on pixels of `px` metres.
///
/// The load of a droplet and its largest cut are a part of the pixel size. In metres, they are
/// the same part of [`RILL_DEPTH_PX`]. The width and the way of a droplet stay in pixels, so the
/// mean depth still follows the pixel size a little.
pub fn rill_cfg(p: &Params, node_seed: u64, px: f64) -> Result<DropCfg, NodeError> {
    let (steps, rounds) = steps_rounds(p, 32);
    let s = p.float32("strength")?.clamp(0.0, 4.0);
    let k = match p.choice("depth")? {
        "metres" => (RILL_DEPTH_PX / px) as f32,
        _ => 1.0,
    };
    Ok(DropCfg {
        spacing: p.float32("spacing")?.clamp(1.0, 16.0),
        steps,
        rounds,
        inertia: p.float32("inertia")?.clamp(0.0, 0.95),
        capacity: 4.0 * k,
        erode: 0.25 * s.min(1.0),
        deposit: 0.0,
        evaporate: 0.02,
        min_slope: 0.01,
        max_cut: 0.15 * s * k,
        brush: RILL_BRUSH,
        loose_only: false,
        seed: hash::combine_seeds(node_seed, p.seed("seed")?),
    })
}

fn halo_m_of(p: &Params, px: f64, steps_default: u32) -> f64 {
    if px > DETAIL_MAX_PX {
        return 0.0;
    }
    let (steps, rounds) = steps_rounds(p, steps_default);
    let c = DropCfg {
        steps,
        rounds,
        ..rill_cfg_default()
    };
    droplets::halo_px(&c) as f64 * px
}

fn rill_cfg_default() -> DropCfg {
    DropCfg {
        spacing: 2.0,
        steps: 32,
        rounds: 2,
        inertia: 0.5,
        capacity: 4.0,
        erode: 0.25,
        deposit: 0.0,
        evaporate: 0.02,
        min_slope: 0.01,
        max_cut: 0.15,
        brush: RILL_BRUSH,
        loose_only: false,
        seed: 0,
    }
}

fn check_region(ctx: &EvalCtx, w: &terrane_core::region::Region) -> Result<(), NodeError> {
    let r = ctx.region();
    if !w.contains_region(&r) {
        return Err(NodeError::Contract(format!(
            "input region {w:?} does not cover {r:?}"
        )));
    }
    Ok(())
}

/// Droplets have no meaning on pixels above [`DETAIL_MAX_PX`]: the node then changes nothing and
/// says so, but not when another node only reads it on large pixels and the result is finer.
fn too_coarse(ctx: &mut EvalCtx) -> bool {
    let px = ctx.region().px;
    if px <= DETAIL_MAX_PX {
        return false;
    }
    // Rounded up to 0.1 m, so that the text never shows the limit itself.
    let shown = (px * 10.0).ceil() / 10.0;
    ctx.warn_unless_finer(
        DETAIL_MAX_PX,
        format!(
            "No effect: one pixel is {shown} m wide, and this node needs {DETAIL_MAX_PX} m or less."
        ),
    );
    true
}

/// Debris Settle.
pub struct DebrisSettle;

impl Node for DebrisSettle {
    fn spec(&self) -> &'static NodeSpec {
        &SETTLE_SPEC
    }
    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        halo_m_of(p, px, 24)
    }
    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            size: 256,
            volume: true,
            ..ConformanceCfg::for_locality(SETTLE_SPEC.locality)
        }
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let coarse = too_coarse(ctx);
        let r = ctx.region();
        let cfg = settle_cfg(ctx.p(), ctx.seed())?;
        let hin = input(ctx, "height")?;
        let w = hin.region;
        check_region(ctx, &w)?;
        let h = finite_copy(hin);
        let loose = match ctx.field("loose") {
            Some(f) => depth_on(Some(f), w),
            None => vec![ctx.p().float32("depth")?.max(0.0); h.len()],
        };
        let out = if coarse {
            droplets::DropOut {
                density: vec![0.0; h.len()],
                h,
                loose,
                ..Default::default()
            }
        } else {
            droplets::run_with(w, &h, Some(&loose), &cfg, &Cancel::of(ctx), |_| {
                ctx.cancelled()
            })?
        };
        let soil: Vec<f32> = out.density.iter().map(|d| soft_mask(*d, 4.0)).collect();
        let height = crop_vec(&out.h, w, r)?;
        let debris = crop_vec(&out.loose, w, r)?;
        let soil = crop_vec(&soil, w, r)?;
        ctx.stat("moved", out.eroded);
        ctx.cancelled()?;
        ctx.set("height", field_of(FieldKind::Height, r, height)?);
        ctx.set("debris", field_of(FieldKind::Height, r, debris)?);
        ctx.set("soil_flow", field_of(FieldKind::Mask, r, soil)?);
        Ok(())
    }
}

/// Rill Lines.
pub struct RillLines;

impl Node for RillLines {
    fn spec(&self) -> &'static NodeSpec {
        &RILL_SPEC
    }
    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        halo_m_of(p, px, 32)
    }
    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            size: 256,
            ..ConformanceCfg::for_locality(RILL_SPEC.locality)
        }
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let coarse = too_coarse(ctx);
        let r = ctx.region();
        let cfg = rill_cfg(ctx.p(), ctx.seed(), r.px)?;
        let hin = input(ctx, "height")?;
        let w = hin.region;
        check_region(ctx, &w)?;
        let h = finite_copy(hin);
        let out = if coarse {
            droplets::DropOut {
                density: vec![0.0; h.len()],
                dir: vec![[0.0; 2]; h.len()],
                h,
                ..Default::default()
            }
        } else {
            droplets::run_with(w, &h, None, &cfg, &Cancel::of(ctx), |_| ctx.cancelled())?
        };
        let mask: Vec<f32> = out.density.iter().map(|d| soft_mask(*d, 3.0)).collect();
        let height = crop_vec(&out.h, w, r)?;
        let mask = crop_vec(&mask, w, r)?;
        let [ox, oy] = w.offset_of(&r).unwrap_or([0, 0]);
        let mut dir = Field::with_channels(FieldKind::Vector2, r, 2);
        for y in 0..r.h as usize {
            for x in 0..r.w as usize {
                let d = out.dir[(oy as usize + y) * w.w as usize + ox as usize + x];
                let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
                if l > 1e-6 {
                    let k = 2 * (y * r.w as usize + x);
                    dir.data_mut()[k] = d[0] / l;
                    dir.data_mut()[k + 1] = d[1] / l;
                }
            }
        }
        ctx.stat("cut", out.eroded);
        ctx.cancelled()?;
        ctx.set("height", field_of(FieldKind::Height, r, height)?);
        ctx.set("mask", field_of(FieldKind::Mask, r, mask)?);
        ctx.set("flow_dir", dir);
        Ok(())
    }
}
