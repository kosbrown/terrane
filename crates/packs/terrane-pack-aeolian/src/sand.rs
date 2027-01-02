//! Wind Sand (`aeolian.wind_sand`): dunes from the slab model (plan 3.13).
//!
//! - `prepare` at S (at most 2048) on the world plus the 5 % margin: the bedrock and the
//!   starting sand (the Sand depth setting plus the optional `sand` input) are sampled onto a
//!   wind-aligned grid ([`crate::slab::WindGrid`]) and quantised into slabs (a fifth of a cell
//!   high). The grid cell is the pixel of S, or a third of the hop length when that is
//!   coarser ([`model_px`]; the inputs are low-passed to it). The slab model runs its sweeps ([`crate::slab::run`]): shadow zones, hops, deposit
//!   by the `collect` and `block` masks, avalanches at the slip angle. The sand is sampled back
//!   onto the world grid at S, softened a little (volume-preserving diffusion of the depth over
//!   about one model cell, which removes the slab steps), and scaled so that its volume
//!   equals the starting volume exactly
//!   (the slabs themselves are conserved exactly by the model). The shadow zones of the final
//!   surface are kept too.
//! - Tile phase on the world pixel grid: the sand depth at S, upsampled with a cubic B-spline
//!   (no negative sand, no overshoot), on the bedrock input; [`TILE_STEPS`] avalanche steps at
//!   the slip angle ([`crate::relax`]); procedural ripples across the wind where the wavelength
//!   spans at least a few pixels. Halo [`HALO_PX`] pixels.

use crate::common::{
    angle, depth_on, field_of, finite_copy, input, int, mask_on, mask_set, metres, number,
    onto_linear, onto_smooth, sim_res_param, tan_deg,
};
use crate::relax::{self, Grid, Rule};
use crate::slab::{self, SlabCfg, SlabIn, WindGrid};
use glam::DVec2;
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::ops::{blur, fmath, hash};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};

/// Avalanche steps of the tile phase (plan 3.13).
pub const TILE_STEPS: u32 = 16;
/// Halo of the tile phase in pixels: one per avalanche step and a margin for the slip-face
/// gradient.
pub const HALO_PX: u32 = TILE_STEPS + 4;
/// Cells per hop of the slab model when S is fine enough ([`model_px`]).
pub const HOP_CELLS: u32 = 3;
/// Slab thickness as a share of the cell size of the model.
pub const SLAB_RATIO: f64 = 0.2;
/// Softening of the slab steps after the model, in model cells (spread of a diffusion).
pub const SOFTEN_CELLS: f64 = 1.0;
/// Share of the depth difference moved per softening step.
pub const SOFTEN_RATE: f32 = 0.1;
/// Share of the excess moved per avalanche step of the tile phase.
pub const TILE_RATE: f32 = 0.125;
/// Ripples appear from this many pixels per wavelength and are full from twice as many.
pub const RIPPLE_MIN_PX: f32 = 2.5;
/// Random-stream salt of the ripple phase noise.
const SALT_RIPPLE: u32 = 0xae02;
/// Seed change of the second (finer) wobble noise of the ripple crests.
const SALT_RIPPLE_FINE: u64 = 0x5a5a;
/// Sand this deep (m) or deeper counts fully for the slip face mask.
const SLIP_SAND_DEPTH_M: f32 = 0.5;
/// A slip face starts at this share of the slip slope and is full at the second (slopes near
/// the angle of repose).
const SLIP_SLOPE_BAND: (f32, f32) = (0.7, 0.95);
/// A slip face starts when the slope faces this much downwind (cosine) and is full at the
/// second.
const SLIP_FACING_BAND: (f32, f32) = (0.3, 0.7);
/// Ripples show fully on sand at least this many ripple heights deep (thin sand has none).
const RIPPLE_FULL_DEPTH: f32 = 4.0;
/// Cell sizes of the two crest wobble noises, in ripple spacings, and their weights in
/// wavelengths: broad bends and smaller kinks.
const RIPPLE_WOBBLE: [(f64, f64); 2] = [(3.0, 1.2), (9.0, 0.8)];
/// Weight of the second harmonic of the ripple profile (a gentle stoss side, a steeper lee).
const RIPPLE_SECOND_HARMONIC: f32 = 0.3;

static PARAMS: &[ParamSpec] = &[
    angle("wind_from", "Wind from", 270.0)
        .group("Wind")
        .help("Direction the wind comes from, in degrees clockwise from north. 270 is a west wind.")
        .mutation(0.2),
    metres("sand_depth", "Sand depth", (0.0, 500.0), (2.0, 40.0), 12.0)
        .group("Sand")
        .help("Even layer of sand spread over the ground before the wind starts. Added to the sand input.")
        .mutation(0.3),
    int("iterations", "Iterations", 1, 600, 300)
        .group("Wind")
        .help("Sweeps of the wind. More sweeps give larger, more regular dunes.")
        .mutation(0.3),
    metres("hop_length", "Hop length", (1.0, 2000.0), (20.0, 120.0), 48.0)
        .group("Wind")
        .help("How far a grain of sand jumps in one hop. Longer hops give wider dunes.")
        .mutation(0.2),
    number("catch_sand", "Catch on sand", (0.05, 1.0), (0.3, 0.9), 0.6)
        .group("Wind")
        .help("Chance that a hopping grain stops on sand."),
    number("catch_bare", "Catch on bare ground", (0.05, 1.0), (0.1, 0.6), 0.4)
        .group("Wind")
        .help("Chance that a hopping grain stops on bare ground."),
    angle("shadow_angle", "Shadow angle", 15.0)
        .group("Wind")
        .help("Behind a crest, the wind leaves a still zone below this angle where sand settles."),
    angle("slip_angle", "Slip angle", 33.0)
        .group("Sand")
        .help("Steepest slope dry sand keeps. Steeper sand slides down the slip face."),
    metres("ripple_height", "Ripple height", (0.0, 5.0), (0.0, 0.6), 0.25)
        .group("Ripples")
        .help("Height of the small ripples on the sand. 0 turns them off."),
    metres("ripple_spacing", "Ripple spacing", (0.2, 200.0), (2.0, 30.0), 10.0)
        .group("Ripples")
        .help("Distance from one ripple crest to the next. Ripples show only where a pixel is small enough."),
    metres("mask_depth", "Mask depth", (0.01, 1000.0), (0.5, 20.0), 2.0)
        .group("Masks")
        .help("Sand depth that gives a full sand mask."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Wind")
        .help("Changes the random hops and the ripple pattern."),
    sim_res_param(),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Wind moves sand over the ground and builds dunes across the wind. Sand jumps \
           downwind, settles behind crests and slides down the steep lee side. The amount of \
           sand stays about the same.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("sand", "Sand", PortKind::Height)
            .optional()
            .combine(Combine::Add),
        InputSpec::new("collect", "Collect", PortKind::Mask).optional(),
        InputSpec::new("block", "Block", PortKind::Mask).optional(),
        InputSpec::new("masks", "Mask set", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("sand_depth", "Sand depth", PortKind::Height),
        OutputSpec::new("bedrock", "Bedrock", PortKind::Height),
        OutputSpec::new("shadow", "Shadow", PortKind::Mask),
        OutputSpec::new("slip_face", "Slip face", PortKind::Mask),
        OutputSpec::new("masks", "Mask set", PortKind::Masks),
    ],
    locality: Locality::Global {
        base_res: 512,
        default_res: 1024,
        max_res: 2048,
    },
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 12000.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 8,
    },
    impl_version: 1,
    ..NodeSpec::new("aeolian.wind_sand", "Wind Sand", "aeolian")
};

/// Settings read from the params.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Unit vector the wind blows to (east, north).
    pub wind: DVec2,
    pub sand_depth: f32,
    pub iterations: u32,
    pub hop_m: f64,
    pub p_sand: f32,
    pub p_bare: f32,
    pub shadow_tan: f32,
    pub slip_tan: f32,
    pub ripple_height: f32,
    pub ripple_spacing: f64,
    pub mask_depth: f32,
    pub seed: u64,
}

/// The settings of the node from its params and the node seed.
pub fn settings(p: &Params, node_seed: u64) -> Result<Settings, NodeError> {
    let from = fmath::to_radians64(p.angle_deg("wind_from")?);
    let (s, c) = fmath::sin_cos64(from);
    Ok(Settings {
        // the wind blows away from where it comes from
        wind: DVec2::new(-s, -c),
        sand_depth: p.float32("sand_depth")?.clamp(0.0, 500.0),
        iterations: p.int("iterations")?.clamp(1, 600) as u32,
        hop_m: p.float("hop_length")?.clamp(1.0, 2000.0),
        p_sand: p.float32("catch_sand")?.clamp(0.05, 1.0),
        p_bare: p.float32("catch_bare")?.clamp(0.05, 1.0),
        shadow_tan: tan_deg(p.angle_deg("shadow_angle")?.clamp(1.0, 60.0)) as f32,
        slip_tan: tan_deg(p.angle_deg("slip_angle")?.clamp(5.0, 80.0)) as f32,
        ripple_height: p.float32("ripple_height")?.clamp(0.0, 5.0),
        ripple_spacing: p.float("ripple_spacing")?.clamp(0.2, 200.0),
        mask_depth: p.float32("mask_depth")?.max(1e-3),
        seed: hash::combine_seeds(node_seed, p.seed("seed")?),
    })
}

/// The `prepare` result: sand depth and shadow zones at S on the prepare region.
#[derive(Clone)]
pub struct SandState {
    pub sand: Arc<Field>,
    pub shadow: Arc<Field>,
    /// Starting and final sand volume over the prepare region (m^3).
    pub volume_in: f64,
    pub volume_out: f64,
    /// Slabs before and after the run (equal: the model conserves them).
    pub slabs_in: i64,
    pub slabs_out: i64,
}

impl SimState for SandState {
    fn bytes(&self) -> u64 {
        self.sand.bytes() + self.shadow.bytes()
    }
    fn field(&self, id: &str) -> Option<&Field> {
        match id {
            "sand" => Some(&self.sand),
            "shadow" => Some(&self.shadow),
            _ => None,
        }
    }
}

/// Bilinear sample of one-channel values on `r` at world point `p` (edge-clamped).
fn sample_world(v: &[f32], r: Region, p: DVec2) -> f32 {
    let x = (p.x - r.origin.x) / r.px - 0.5;
    let y = (p.y - r.origin.y) / r.px - 0.5;
    let (w, h) = (r.w as i64, r.h as i64);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = ((x - x0) as f32, (y - y0) as f32);
    let at = |i: i64, j: i64| v[(j.clamp(0, h - 1) * w + i.clamp(0, w - 1)) as usize];
    let (i, j) = (x0 as i64, y0 as i64);
    let a = at(i, j) + (at(i + 1, j) - at(i, j)) * fx;
    let b = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * fx;
    a + (b - a) * fy
}

/// Values on `r` sampled onto the inside cells of `g` (0 outside).
fn to_grid(g: &WindGrid, v: &[f32], r: Region) -> Vec<f32> {
    let mut out = vec![0.0; g.w * g.h];
    for j in 0..g.h {
        let (a, b) = g.seg[j];
        for i in a as usize..b as usize {
            out[j * g.w + i] = sample_world(v, r, g.center(i, j));
        }
    }
    out
}

/// Values on the inside cells of `g` sampled onto the pixel centres of `r`.
fn from_grid(g: &WindGrid, v: &[f32], r: Region) -> Vec<f32> {
    let mut out = Vec::with_capacity(r.pixel_count() as usize);
    for y in 0..r.h as i64 {
        for x in 0..r.w as i64 {
            out.push(g.sample(v, r.pixel_center(x, y)).unwrap_or(0.0));
        }
    }
    out
}

/// Cell size of the slab model for a simulation pixel size `px_s`: at least `px_s`, and so
/// coarse that a hop spans [`HOP_CELLS`] cells. So the dunes have the same size in cells at
/// every S (their size in metres follows the hop length) and the model cost does not grow
/// with S once the pixels are finer than a third of a hop.
pub fn model_px(s: &Settings, px_s: f64) -> f64 {
    px_s.max(s.hop_m / HOP_CELLS as f64)
}

/// The slab model settings at cell size `px`.
pub fn slab_cfg(s: &Settings, px: f64) -> SlabCfg {
    SlabCfg {
        hop: (s.hop_m / px).round().clamp(1.0, 64.0) as u32,
        slab: (px * SLAB_RATIO) as f32,
        px: px as f32,
        shadow_tan: s.shadow_tan,
        repose_tan: s.slip_tan,
        p_sand: s.p_sand,
        p_bare: s.p_bare,
        sweeps: s.iterations,
        seed: s.seed,
    }
}

fn prepare_impl(ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
    let s = settings(ctx.p(), ctx.seed())?;
    let h = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let p = h.region;
    let bed_p = finite_copy(h);
    let extra = depth_on(ctx.field("sand"), p);
    let sand0: Vec<f32> = extra.iter().map(|d| d + s.sand_depth).collect();
    let volume_in: f64 = sand0.iter().map(|v| *v as f64).sum::<f64>() * p.px * p.px;
    let collect = ctx.field("collect").map(|f| mask_on(Some(f), p, 0.0));
    let block = ctx.field("block").map(|f| mask_on(Some(f), p, 0.0));

    let mpx = model_px(&s, p.px);
    let g = WindGrid::new(p.rect(), mpx, s.wind);
    let cfg = slab_cfg(&s, mpx);
    // inputs filtered to the model cell when it is coarser than S (no aliasing)
    let pre = |v: &[f32]| -> Result<Vec<f32>, NodeError> {
        if mpx <= p.px * 1.5 {
            return Ok(v.to_vec());
        }
        let f = field_of(FieldKind::Scalar, p, v.to_vec())?;
        Ok(blur::gaussian(&f, p, 0.5 * mpx)?.data().to_vec())
    };
    let bed_g = to_grid(&g, &pre(&bed_p)?, p);
    let sand_g = to_grid(&g, &pre(&sand0)?, p);
    let col_g = match &collect {
        Some(c) => Some(to_grid(&g, &pre(c)?, p)),
        None => None,
    };
    let blk_g = match &block {
        Some(c) => Some(to_grid(&g, &pre(c)?, p)),
        None => None,
    };
    let slabs: Vec<i32> = sand_g
        .iter()
        .map(|v| (v / cfg.slab).round().clamp(0.0, i32::MAX as f32 / 4.0) as i32)
        .collect();
    let slabs_in: i64 = slabs.iter().map(|v| *v as i64).sum();
    let total = s.iterations.max(1) as f32;
    let inp = SlabIn {
        bed: &bed_g,
        collect: col_g.as_deref(),
        block: blk_g.as_deref(),
    };
    let out = {
        let c = &*ctx;
        slab::run(&g, &cfg, &inp, slabs, |i| {
            c.progress(i as f32 / total);
            c.cancelled()
        })?
    };
    ctx.cancelled()?;
    let slabs_out: i64 = out.iter().map(|v| *v as i64).sum();
    let depth_g: Vec<f32> = out.iter().map(|n| *n as f32 * cfg.slab).collect();
    let shadow_g = slab::shadow_map(&g, &bed_g, &out, &cfg);
    let mut sand_p = from_grid(&g, &depth_g, p);
    // soften the slab steps of the model grid (volume-preserving diffusion of the depth)
    let steps = relax::diffuse_steps(SOFTEN_CELLS * mpx / p.px, SOFTEN_RATE, 64);
    relax::relax(
        Grid::of(&p),
        &bed_p,
        &mut sand_p,
        Rule::Diffuse {
            rate: SOFTEN_RATE,
            tan: f32::INFINITY,
        },
        steps,
        || ctx.cancelled(),
    )?;
    // exact volume: scale the sampled sand to the starting volume
    let sampled: f64 = sand_p.iter().map(|v| *v as f64).sum::<f64>() * p.px * p.px;
    ctx.stat("model_cell_m", mpx);
    if sampled > 0.0 {
        let k = volume_in / sampled;
        for v in sand_p.iter_mut() {
            *v = (*v as f64 * k) as f32;
        }
    }
    let volume_out: f64 = sand_p.iter().map(|v| *v as f64).sum::<f64>() * p.px * p.px;
    let shadow_p = from_grid(&g, &shadow_g, p);
    ctx.stat("sand_volume_m3", volume_out);
    ctx.stat("slabs", slabs_out as f64);
    Ok(GlobalState::new(SandState {
        sand: Arc::new(field_of(FieldKind::Height, p, sand_p)?),
        shadow: Arc::new(field_of(FieldKind::Mask, p, shadow_p)?),
        volume_in,
        volume_out,
        slabs_in,
        slabs_out,
    }))
}

/// Smooth value noise in `[0, 1)` on world cells of `cell` metres (world-anchored).
fn value_noise(seed: u64, p: DVec2, cell: f64) -> f32 {
    let x = p.x / cell;
    let y = p.y / cell;
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = ((x - x0) as f32, (y - y0) as f32);
    let (ix, iy) = (x0 as i64, y0 as i64);
    let n = |a: i64, b: i64| hash::hash_unit(seed, SALT_RIPPLE, a, b, 0);
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let a = fmath::lerp(n(ix, iy), n(ix + 1, iy), sx);
    let b = fmath::lerp(n(ix, iy + 1), n(ix + 1, iy + 1), sx);
    fmath::lerp(a, b, sy)
}

/// Ripple offset (m) at world point `p`: crests across the wind, steep side downwind, wavy
/// crest lines. Zero mean along the wind.
pub fn ripple(s: &Settings, p: DVec2) -> f32 {
    let lambda = s.ripple_spacing;
    let along = p.dot(s.wind) / lambda;
    let [(cell_a, weight_a), (cell_b, weight_b)] = RIPPLE_WOBBLE;
    let wobble = value_noise(s.seed, p, cell_a * lambda) as f64 * weight_a
        + value_noise(s.seed ^ SALT_RIPPLE_FINE, p, cell_b * lambda) as f64 * weight_b;
    let phase = (along + wobble).rem_euclid(1.0);
    let t = (phase * std::f64::consts::TAU) as f32;
    // a gentle stoss side and a steeper lee: first two terms of a sawtooth
    let v = fmath::sin(t) + RIPPLE_SECOND_HARMONIC * fmath::sin(2.0 * t);
    0.5 * s.ripple_height * v
}

/// How much of the ripple shows at pixel size `px`.
pub fn ripple_fade(s: &Settings, px: f64) -> f32 {
    let k = (s.ripple_spacing / px) as f32;
    fmath::saturate((k - RIPPLE_MIN_PX) / RIPPLE_MIN_PX)
}

fn eval_impl(ctx: &mut EvalCtx) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let s = settings(ctx.p(), ctx.seed())?;
    let st = ctx
        .global::<SandState>()
        .ok_or_else(|| NodeError::Contract("aeolian.wind_sand: no prepare state".into()))?
        .clone();
    let hin = input(ctx, "height")?;
    let w = hin.region;
    if !w.contains_region(&r) {
        return Err(NodeError::Contract(format!(
            "aeolian.wind_sand: input region {w:?} does not cover {r:?}"
        )));
    }
    let bed = finite_copy(hin);
    let mut sand: Vec<f32> = onto_smooth(&st.sand, w)
        .data()
        .iter()
        .map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 })
        .collect();
    let (ww, wh) = (w.w as usize, w.h as usize);
    relax::relax(
        Grid::of(&w),
        &bed,
        &mut sand,
        Rule::Talus {
            tan: s.slip_tan,
            rate: TILE_RATE,
        },
        TILE_STEPS,
        || ctx.cancelled(),
    )?;
    ctx.cancelled()?;
    // slip faces: slope near the slip angle, facing downwind, on sand
    let [ox, oy] = w
        .offset_of(&r)
        .ok_or_else(|| NodeError::Contract("aeolian.wind_sand: region offset".into()))?;
    let (ox, oy) = (ox as usize, oy as usize);
    let surf = |x: usize, y: usize| {
        let i = y.min(wh - 1) * ww + x.min(ww - 1);
        bed[i] + sand[i]
    };
    let inv = 1.0 / (2.0 * w.px) as f32;
    let fade = ripple_fade(&s, r.px);
    let n = r.pixel_count() as usize;
    let mut slip = Vec::with_capacity(n);
    let mut depth = Vec::with_capacity(n);
    let mut height = Vec::with_capacity(n);
    let mut bedrock = Vec::with_capacity(n);
    for y in 0..r.h as usize {
        for x in 0..r.w as usize {
            let (wx, wy) = (ox + x, oy + y);
            let i = wy * ww + wx;
            let gx = (surf(wx + 1, wy) - surf(wx.saturating_sub(1), wy)) * inv;
            let gy = (surf(wx, wy + 1) - surf(wx, wy.saturating_sub(1))) * inv;
            let g = (gx * gx + gy * gy).sqrt();
            let facing = if g > 0.0 {
                -(gx * s.wind.x as f32 + gy * s.wind.y as f32) / g
            } else {
                0.0
            };
            let sf = slip_face(g, facing, sand[i], s.slip_tan);
            let mut d = sand[i];
            if fade > 0.0 && s.ripple_height > 0.0 {
                let p = r.pixel_center(x as i64, y as i64);
                let k =
                    fade * (1.0 - sf) * fmath::saturate(d / (RIPPLE_FULL_DEPTH * s.ripple_height));
                d = (d + k * ripple(&s, p)).max(0.0);
            }
            slip.push(sf);
            depth.push(d);
            height.push(bed[i] + d);
            bedrock.push(bed[i]);
        }
    }
    let shadow: Vec<f32> = onto_linear(&st.shadow, r)
        .data()
        .iter()
        .map(|v| fmath::saturate(*v))
        .collect();
    let sand_mask: Vec<f32> = depth
        .iter()
        .map(|d| fmath::saturate(d / s.mask_depth))
        .collect();
    let depth_f = field_of(FieldKind::Height, r, depth)?;
    let masks = mask_set(
        ctx.masks("masks"),
        r,
        vec![
            ("sand", field_of(FieldKind::Mask, r, sand_mask)?),
            ("sand_depth", depth_f.clone()),
        ],
    )?;
    ctx.stat("sand_volume_m3", st.volume_out);
    ctx.cancelled()?;
    ctx.set("height", field_of(FieldKind::Height, r, height)?);
    ctx.set("sand_depth", depth_f);
    ctx.set("bedrock", field_of(FieldKind::Height, r, bedrock)?);
    ctx.set("shadow", field_of(FieldKind::Mask, r, shadow)?);
    ctx.set("slip_face", field_of(FieldKind::Mask, r, slip)?);
    ctx.set("masks", masks);
    Ok(())
}

/// The slip face mask (0..1) of a pixel with slope `g` (tan), downwind facing `facing`
/// (cosine) and `sand` metres of sand: slopes near the slip angle that face downwind, on sand.
fn slip_face(g: f32, facing: f32, sand: f32, slip_tan: f32) -> f32 {
    let on_sand = fmath::saturate(sand / SLIP_SAND_DEPTH_M);
    fmath::smoothstep(
        SLIP_SLOPE_BAND.0 * slip_tan,
        SLIP_SLOPE_BAND.1 * slip_tan,
        g,
    ) * fmath::smoothstep(SLIP_FACING_BAND.0, SLIP_FACING_BAND.1, facing)
        * on_sand
}

/// Wind Sand.
pub struct WindSand;

impl Node for WindSand {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn halo_m(&self, _p: &Params, px: f64, input: &str) -> f64 {
        // Masks too: on the region of Height, the nodes before this one run only one time
        if input == "height" || input == "masks" {
            HALO_PX as f64 * px
        } else {
            0.0
        }
    }
    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            size: 128,
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        prepare_impl(ctx)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        eval_impl(ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wind_from_west_blows_east() {
        let p = Params::defaults(PARAMS);
        let s = settings(&p, 0).unwrap();
        assert!((s.wind - DVec2::X).length() < 1e-9);
        let p = p.with("wind_from", terrane_core::params::ParamValue::Angle(0.0));
        let s = settings(&p, 0).unwrap();
        assert!((s.wind - DVec2::new(0.0, -1.0)).length() < 1e-9);
    }

    #[test]
    fn ripples_are_world_anchored_and_fade() {
        let s = settings(&Params::defaults(PARAMS), 3).unwrap();
        let p = DVec2::new(1234.5, 987.25);
        assert_eq!(ripple(&s, p).to_bits(), ripple(&s, p).to_bits());
        assert!(ripple(&s, p).abs() <= 0.65 * s.ripple_height + 1e-6);
        assert_eq!(ripple_fade(&s, 16.0), 0.0);
        assert_eq!(ripple_fade(&s, 1.0), 1.0);
        // zero mean along the wind
        let m: f64 = (0..10_000)
            .map(|i| ripple(&s, DVec2::new(i as f64 * 0.0371, 5.0)) as f64)
            .sum::<f64>()
            / 10_000.0;
        assert!(m.abs() < 0.02 * s.ripple_height as f64, "{m}");
    }

    #[test]
    fn world_sampling_round_trip() {
        let r = Region::on_grid(2.0, 3, -4, 8, 6);
        let v: Vec<f32> = (0..48).map(|i| i as f32).collect();
        assert_eq!(sample_world(&v, r, r.pixel_center(2, 3)), 26.0);
        let g = WindGrid::new(r.rect(), 2.0, DVec2::X);
        let gv = to_grid(&g, &v, r);
        assert_eq!(from_grid(&g, &gv, r), v);
    }
}
