//! Mineral Staining (`weather.mineral_staining`, plan 3.18): mineral streaks and salt.
//!
//! `prepare` at the simulation resolution S (world plus 5 %):
//!
//! - **Sources**: patches of seeping minerals, a value noise of period "Patch size" (3 octaves;
//!   octaves finer than two pixels are left out and the cut softens on large pixels, so a
//!   coarse S shows the average of a fine one) cut at the "Coverage" share (1 = everywhere),
//!   only on slopes steeper than "Source slope" (soft by 5°), times the optional `source` mask.
//! - **Streaks**: the stain runs down the steepest descent and fades with the distance it ran.
//!   One line starts in every cell of a world lattice of "Streak spacing" (at a hashed point of
//!   the cell, where there is a source). It walks down the gradient (bilinear, half-cell
//!   steps, so lines are straight on a plane at any angle, with no 8-direction grid pattern)
//!   and stamps `source exp(-distance / length)` with a tent a quarter of the width wide (at
//!   least one cell). Each cell keeps the largest value, so the order of the lines does not
//!   matter. Lines spread on ridges and gather in gullies, as running water does. The lattice
//!   is in world metres, so the lines are the same at every S (thinner on finer pixels).
//! - **Salt basins**: the height is flooded from the edges (`ops::flow::priority_flood`). Closed
//!   basins at least "Min basin depth" deep and with at least the area of a square of side
//!   "Min basin size" keep their spill level.
//!
//! Tile phase (every level): the state (stain, basin level, basin flag, slope) is brought onto
//! the region by joint bilateral upsampling guided by the full-resolution height
//! ([`crate::jbu`]). At every pixel the water depth below the spill level is
//! `level - height` with the fine height, so shoreline rings (bands every "Ring spacing" metres
//! of depth, fading after "Rings" bands) stay sharp at any resolution. Where one pixel spans
//! more than about half a ring the rings fade to their mean (no moire). Flats and the floor
//! below the last ring get a crust. The colour is the input colour (or "Base color") tinted by
//! the stain, then by salt.

use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{GlobalState, Node, SimState};
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, render_many};
use terrane_core::noise::value::NoiseKey;
use terrane_core::ops::flow::priority_flood::{Grid, Outlets, priority_flood};
use terrane_core::ops::gradient::gradient;
use terrane_core::ops::{fmath, hash, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

use crate::common::{
    amount, angle, field_of, finite_copy, guide_param, input, mask_on, metres, mix_rgb, rgba_on,
    sim_res_param, srgb8, tan_deg, values_on,
};
use crate::jbu;

/// Hash salt of the source noise.
pub const SOURCE_SALT: u32 = 0x5354_4e53; // "STNS"

/// Hash salt of the streak start points.
pub const START_SALT: u32 = 0x4c49_4e45; // "LINE"

/// Width of a ring band as a share of the ring spacing (half width of the peak).
pub const RING_WIDTH: f32 = 0.18;

/// Mean of the ring profile over one spacing (what rings fade to on coarse pixels).
pub const RING_MEAN: f32 = RING_WIDTH;

const PRESETS: &[(&str, &str)] = &[
    ("iron", "Iron"),
    ("manganese", "Manganese"),
    ("copper", "Copper"),
    ("carbonate", "Carbonate"),
    ("custom", "Custom"),
];

/// Stain colour of a preset id (linear RGBA); `None` for "custom" and unknown ids.
pub fn preset_color(id: &str) -> Option<[f32; 4]> {
    match id {
        "iron" => Some(srgb8(150, 78, 38)),
        "manganese" => Some(srgb8(48, 40, 36)),
        "copper" => Some(srgb8(74, 142, 118)),
        "carbonate" => Some(srgb8(226, 220, 204)),
        _ => None,
    }
}

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "preset",
        "Mineral",
        ParamKind::Enum {
            options: PRESETS,
            default: "iron",
        },
    )
    .group("Stain")
    .help("Colour of the stain: rusty iron, dark manganese, green copper or pale carbonate."),
    ParamSpec::new(
        "stain_color",
        "Stain color",
        ParamKind::Color {
            default: [0.3, 0.08, 0.02, 1.0],
        },
    )
    .group("Stain")
    .visible_when(Cond::Is {
        param: "preset",
        value: CondValue::Enum("custom"),
    })
    .help("Colour of the stain when Mineral is Custom."),
    amount("amount", "Amount", 0.7)
        .group("Stain")
        .mutation(0.3)
        .help("How strongly the stain tints the colour."),
    metres(
        "streak_length",
        "Streak length",
        (1.0, 50_000.0),
        (20.0, 2000.0),
        250.0,
    )
    .group("Stain")
    .mutation(0.3)
    .help("Distance down the slope over which a streak fades out."),
    metres(
        "streak_spacing",
        "Streak spacing",
        (0.5, 5000.0),
        (2.0, 200.0),
        40.0,
    )
    .group("Stain")
    .mutation(0.3)
    .help("Distance between streaks. A streak is about half as wide."),
    amount("coverage", "Coverage", 0.25)
        .group("Sources")
        .mutation(0.3)
        .help("Share of steep ground where minerals seep out."),
    metres(
        "patch_size",
        "Patch size",
        (1.0, 20_000.0),
        (10.0, 1000.0),
        60.0,
    )
    .group("Sources")
    .mutation(0.3)
    .help("Size of the seeping patches. Small patches give thin streaks."),
    angle("source_slope", "Source slope", 30.0)
        .group("Sources")
        .help("Minerals seep out only on slopes steeper than this."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Sources")
        .help("Changes where the patches are."),
    ParamSpec::new(
        "base_color",
        "Base color",
        ParamKind::Color {
            default: [0.216, 0.2, 0.178, 1.0],
        },
    )
    .group("Look")
    .help("Colour of the ground when no colour is connected."),
    amount("salt", "Salt", 0.8)
        .group("Salt")
        .help("How strongly salt shows in closed basins. 0 turns salt off."),
    ParamSpec::new(
        "salt_color",
        "Salt color",
        ParamKind::Color {
            default: [0.87, 0.85, 0.8, 1.0],
        },
    )
    .group("Salt")
    .help("Colour of salt rings and crust."),
    metres(
        "ring_spacing",
        "Ring spacing",
        (0.05, 500.0),
        (0.5, 20.0),
        2.0,
    )
    .group("Salt")
    .help("Depth between two shoreline rings."),
    ParamSpec::new(
        "rings",
        "Rings",
        ParamKind::Int {
            min: 1,
            max: 32,
            default: 4,
        },
    )
    .group("Salt")
    .help("Number of rings below the shoreline before they fade."),
    metres(
        "min_depth",
        "Min basin depth",
        (0.0, 1000.0),
        (0.0, 20.0),
        2.0,
    )
    .group("Salt")
    .help("Basins shallower than this get no salt."),
    metres(
        "min_size",
        "Min basin size",
        (0.0, 10_000.0),
        (0.0, 1000.0),
        100.0,
    )
    .group("Salt")
    .help("Basins smaller than a square of this side get no salt."),
    angle("crust_slope", "Crust slope", 3.0)
        .group("Salt")
        .help("Basin floors flatter than this get a salt crust."),
    guide_param(),
    sim_res_param(),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Stains rock with minerals that seep out of steep slopes and run down in streaks, \
           and leaves salt rings and crusts in closed basins. Choose iron, manganese, copper or \
           carbonate.",
    impl_version: 1,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("color", "Color", PortKind::Color).optional(),
        InputSpec::new("source", "Source", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("color", "Color", PortKind::Color),
        OutputSpec::new("stain", "Stain", PortKind::Mask),
        OutputSpec::new("salt", "Salt", PortKind::Mask),
    ],
    params: PARAMS,
    locality: Locality::Global {
        base_res: 512,
        default_res: 1024,
        max_res: 8192,
    },
    maskable: true,
    primary: Some(("color", "color")),
    cost: NodeCost {
        ns_per_px: 750.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 10,
    },
    ..NodeSpec::new("weather.mineral_staining", "Mineral Staining", "Weather")
};

/// Settings of the stain kernel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StainCfg {
    pub coverage: f32,
    pub patch_m: f64,
    pub source_tan: [f32; 2],
    pub length_m: f64,
    pub width_m: f64,
    pub seed: u64,
}

impl StainCfg {
    /// The settings of a parameter set.
    pub fn of(p: &Params) -> Result<Self, NodeError> {
        let a = p.angle_deg("source_slope")?.clamp(0.0, 89.0);
        Ok(Self {
            coverage: p.float32("coverage")?.clamp(0.0, 1.0),
            patch_m: p.float("patch_size")?.clamp(1.0, 20_000.0),
            source_tan: [tan_deg(a - 5.0), tan_deg(a + 5.0)],
            length_m: p.float("streak_length")?.clamp(1.0, 50_000.0),
            width_m: p.float("streak_spacing")?.clamp(0.5, 5000.0),
            seed: p.seed("seed")?,
        })
    }
}

/// Source strength per cell of `r` (0..1): noise patches on steep slopes times `mask`.
pub fn sources(
    r: Region,
    slope_tan: &[f32],
    mask: Option<&[f32]>,
    cfg: &StainCfg,
) -> Result<Vec<f32>, NodeError> {
    let n = r.pixel_count() as usize;
    if slope_tan.len() != n || mask.is_some_and(|m| m.len() != n) {
        return Err(NodeError::Contract("weather: source sizes".into()));
    }
    let mut noise = Field::new(FieldKind::Scalar, r);
    // octaves finer than two pixels are left out, and the cut softens on pixels that are large
    // against the patches, so a coarse S shows the average of what a fine S shows
    let rel = (r.px / cfg.patch_m) as f32;
    let mut octaves = 1u32;
    while octaves < 3 && cfg.patch_m / f64::from(1u32 << octaves) >= 2.0 * r.px {
        octaves += 1;
    }
    let fbm = Fbm::new(
        NoiseKey::new(cfg.seed, SOURCE_SALT),
        Basis::Value,
        FbmMode::Standard,
        cfg.patch_m as f32,
        octaves,
        2.0,
        0.5,
    )?;
    let plan = fbm.plan()?;
    render_many(&mut noise, |ps, row| plan.eval_many(ps, row))?;
    // value noise of 3 octaves lies mostly in -0.6..0.6: the cut moves through that range
    let t = 0.6 - 1.2 * cfg.coverage;
    let soft = 0.06 + 0.4 * rel.min(4.0);
    let nd = noise.data();
    Ok((0..n)
        .map(|i| {
            let patch = if cfg.coverage <= 0.0 {
                0.0
            } else if cfg.coverage >= 1.0 {
                1.0
            } else {
                fmath::smoothstep(t - soft, t + soft, nd[i])
            };
            let steep = fmath::smoothstep(cfg.source_tan[0], cfg.source_tan[1], slope_tan[i]);
            patch * steep * mask.map_or(1.0, |m| m[i])
        })
        .collect())
}

/// Settings of the streak lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineCfg {
    /// Fade length (metres).
    pub length_m: f64,
    /// Spacing and width of the lines (metres).
    pub width_m: f64,
    pub seed: u64,
}

/// One streak line starts in every world lattice cell of size `width` (at a hashed point of
/// the cell) where the source strength there is at least this.
pub const MIN_START: f32 = 0.05;

/// Lines end below this intensity.
pub const MIN_INTENSITY: f32 = 0.01;

/// The streak pass (see the module docs): `src` and `grad` = (dz/dx, dz/dy) per cell of `r`.
/// Lines start at hashed points of a world lattice of the streak width, walk down the gradient
/// in half-cell steps and stamp `src(start) exp(-distance / length)` with a tent of radius
/// `max(1 cell, width / 4)`, keeping the largest value per cell (so the order of the lines does
/// not matter). Lines are at least one cell apart. Checks `cancelled` every 256 lines.
pub fn streaks(
    src: &[f32],
    grad: &[[f32; 2]],
    r: Region,
    cfg: &LineCfg,
    mut cancelled: impl FnMut() -> Result<(), NodeError>,
) -> Result<Vec<f32>, NodeError> {
    let (wu, hu) = (r.w as usize, r.h as usize);
    let n = wu * hu;
    if src.len() != n || grad.len() != n {
        return Err(NodeError::Contract("weather: streak sizes".into()));
    }
    let px = r.px;
    if !(px.is_finite()
        && px > 0.0
        && cfg.length_m.is_finite()
        && cfg.length_m > 0.0
        && cfg.width_m.is_finite()
        && cfg.width_m > 0.0)
    {
        return Err(NodeError::Contract("weather: streak sizes".into()));
    }
    let mut out = vec![0.0f32; n];
    if n == 0 {
        return Ok(out);
    }
    let gx: Vec<f32> = grad.iter().map(|g| g[0]).collect();
    let gy: Vec<f32> = grad.iter().map(|g| g[1]).collect();
    // lattice cells of the streak spacing covering r; at most one line per cell (lines closer
    // than a cell would only stamp the same cells again)
    let wm = cfg.width_m.max(px);
    let (x0, y0) = (r.origin.x, r.origin.y);
    let (x1, y1) = (x0 + r.w as f64 * px, y0 + r.h as f64 * px);
    let (lx0, lx1) = ((x0 / wm).floor() as i64, (x1 / wm).ceil() as i64);
    let (ly0, ly1) = ((y0 / wm).floor() as i64, (y1 / wm).ceil() as i64);
    let radius = (0.25 * cfg.width_m / px).max(1.0) as f32;
    let reach = radius.ceil() as i64;
    let step = 0.5f32;
    // a line ends after 4 fade lengths, and at the latest after twice the grid's perimeter
    let max_steps = ((4.0 * cfg.length_m / px) / step as f64)
        .ceil()
        .min(4.0 * (wu + hu) as f64 / step as f64) as u32;
    let fade = fmath::exp64(-(step as f64) * px / cfg.length_m) as f32;
    let mut lines = 0u64;
    for ly in ly0..ly1 {
        for lx in lx0..lx1 {
            lines += 1;
            if lines.is_multiple_of(256) {
                cancelled()?;
            }
            let jx = hash::hash_unit(cfg.seed, START_SALT, lx, ly, 0) as f64;
            let jy = hash::hash_unit(cfg.seed, START_SALT, lx, ly, 1) as f64;
            // start in cell coordinates (pixel centres at integers)
            let mut x = (((lx as f64 + jx) * wm - x0) / px - 0.5) as f32;
            let mut y = (((ly as f64 + jy) * wm - y0) / px - 0.5) as f32;
            if !(x >= 0.0 && y >= 0.0 && x <= (wu - 1) as f32 && y <= (hu - 1) as f32) {
                continue;
            }
            let mut v = bilinear(src, wu, hu, x, y);
            if v < MIN_START {
                continue;
            }
            for _ in 0..max_steps {
                stamp(&mut out, wu, hu, x, y, radius, reach, v);
                let (dx, dy) = (bilinear(&gx, wu, hu, x, y), bilinear(&gy, wu, hu, x, y));
                let m = (dx * dx + dy * dy).sqrt();
                if !(m.is_finite() && m > 1e-6) {
                    break;
                }
                x -= step * dx / m;
                y -= step * dy / m;
                v *= fade;
                if v < MIN_INTENSITY
                    || !(x >= 0.0 && y >= 0.0 && x <= (wu - 1) as f32 && y <= (hu - 1) as f32)
                {
                    break;
                }
            }
        }
    }
    Ok(out)
}

/// Keeps the largest of `out` and `v` times a tent of `radius` cells around `(x, y)`.
#[allow(clippy::too_many_arguments)]
#[inline]
fn stamp(out: &mut [f32], w: usize, h: usize, x: f32, y: f32, radius: f32, reach: i64, v: f32) {
    let (cx, cy) = (x.round() as i64, y.round() as i64);
    for j in (cy - reach).max(0)..=(cy + reach).min(h as i64 - 1) {
        for i in (cx - reach).max(0)..=(cx + reach).min(w as i64 - 1) {
            let (dx, dy) = (i as f32 - x, j as f32 - y);
            let d = (dx * dx + dy * dy).sqrt();
            let t = 1.0 - d / (radius + 0.5);
            if t > 0.0 {
                let o = &mut out[j as usize * w + i as usize];
                *o = o.max(v * t.min(1.0));
            }
        }
    }
}

/// Bilinear sample of `v` (`w` x `h`, row-major) at cell coordinates `(x, y)`, edges clamped.
#[inline]
fn bilinear(v: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let xf = x.clamp(0.0, (w - 1) as f32);
    let yf = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (xf.floor() as usize, yf.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (xf - x0 as f32, yf - y0 as f32);
    let a = v[y0 * w + x0] + (v[y0 * w + x1] - v[y0 * w + x0]) * tx;
    let b = v[y1 * w + x0] + (v[y1 * w + x1] - v[y1 * w + x0]) * tx;
    a + (b - a) * ty
}

/// Closed basins: spill level per cell (the filled height) and a basin flag (1 in basins at
/// least `min_depth` deep and `min_cells` cells large, else 0).
pub fn basins(
    height: &[f32],
    w: u32,
    h: u32,
    min_depth: f32,
    min_cells: f64,
) -> Result<(Vec<f32>, Vec<f32>), NodeError> {
    let grid = Grid::new(w, h)?;
    let fl = priority_flood(height, grid, &Outlets::EDGES)?;
    let deep: Vec<bool> = fl
        .lakes
        .iter()
        .map(|l| l.max_depth() >= min_depth && l.cells as f64 >= min_cells)
        .collect();
    let flag = fl
        .lake
        .iter()
        .map(|&id| {
            if id != 0 && deep.get(id as usize - 1).copied().unwrap_or(false) {
                1.0
            } else {
                0.0
            }
        })
        .collect();
    Ok((fl.filled, flag))
}

/// Ring value (0..1) at `depth` metres below the spill level: a band every `spacing` metres
/// (the shoreline is the first), fading out after `rings` bands. `phase_per_px` is the change
/// of `depth / spacing` across one pixel; above about 0.3 the bands fade to their mean.
pub fn ring(depth: f32, spacing: f32, rings: u32, phase_per_px: f32) -> f32 {
    if !(depth.is_finite() && spacing > 0.0) || depth < 0.0 {
        return 0.0;
    }
    let ph = depth / spacing;
    let f = fmath::fract(ph);
    let d = f.min(1.0 - f);
    let band = 1.0 - fmath::smoothstep(0.0, RING_WIDTH, d);
    let amp = 1.0 - fmath::smoothstep(0.3, 0.6, phase_per_px.max(0.0));
    let v = RING_MEAN + (band - RING_MEAN) * amp;
    let fade = 1.0 - fmath::smoothstep(rings.max(1) as f32 - 0.5, rings.max(1) as f32 + 0.5, ph);
    v * fade
}

/// Salt (0..1) at a pixel: `basin` (0..1, upsampled flag), `depth` below the spill level,
/// `slope` (tan) and the pixel size `px`. Rings on the shore slopes, crust on flats and on the
/// floor deeper than the last ring.
#[allow(clippy::too_many_arguments)]
pub fn salt_at(
    basin: f32,
    depth: f32,
    slope: f32,
    px: f32,
    spacing: f32,
    rings: u32,
    crust_tan: f32,
    amount: f32,
) -> f32 {
    let bw = fmath::smoothstep(0.3, 0.7, basin);
    if bw <= 0.0 || amount <= 0.0 {
        return 0.0;
    }
    let s = if slope.is_finite() {
        slope.max(0.0)
    } else {
        0.0
    };
    // crust on flats and on the floor below the last ring
    let below = rings.max(1) as f32 * spacing;
    let deep = fmath::smoothstep(below, below + spacing, depth.max(0.0));
    let flat = (1.0 - fmath::smoothstep(0.5 * crust_tan, crust_tan.max(1e-5), s)).max(deep);
    let on_slope = 1.0 - flat;
    let r = ring(depth, spacing, rings, s * px / spacing) * on_slope;
    (amount * bw * r.max(0.9 * flat)).clamp(0.0, 1.0)
}

/// The `prepare` result: stain, spill level, basin flag and slope at S (4 channels) and the
/// height they were computed on.
pub struct StainState {
    pub state: Arc<Field>,
    pub guide: Arc<Field>,
}

impl SimState for StainState {
    fn bytes(&self) -> u64 {
        self.state.bytes() + self.guide.bytes()
    }
    fn field(&self, id: &str) -> Option<&Field> {
        match id {
            "state" => Some(&self.state),
            "guide" => Some(&self.guide),
            _ => None,
        }
    }
}

fn prepare_impl(ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
    let cfg = StainCfg::of(ctx.p())?;
    let min_depth = ctx.p().float32("min_depth")?.max(0.0);
    let min_size = ctx.p().float("min_size")?.max(0.0);
    let hf = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let r = hf.region;
    let h = finite_copy(hf);
    let hfield = field_of(FieldKind::Height, r, h.clone())?;
    let g = gradient(&hfield, r)?;
    let grad: Vec<[f32; 2]> = g
        .data()
        .chunks_exact(2)
        .map(|v| {
            let f = |a: f32| if a.is_finite() { a } else { 0.0 };
            [f(v[0]), f(v[1])]
        })
        .collect();
    let slope: Vec<f32> = grad
        .iter()
        .map(|v| (v[0] * v[0] + v[1] * v[1]).sqrt())
        .collect();
    let mask = mask_on(ctx.field("source"), r);
    ctx.cancelled()?;
    let src = sources(r, &slope, mask.as_deref(), &cfg)?;
    ctx.cancelled()?;
    let s = streaks(
        &src,
        &grad,
        r,
        &LineCfg {
            length_m: cfg.length_m,
            width_m: cfg.width_m,
            seed: cfg.seed,
        },
        || ctx.cancelled(),
    )?;
    let min_cells = min_size * min_size / (r.px * r.px);
    let (level, basin) = basins(&h, r.w, r.h, min_depth, min_cells)?;
    ctx.cancelled()?;
    let mut state = Field::with_channels(FieldKind::Scalar, r, 4);
    for (i, px) in state.data_mut().chunks_exact_mut(4).enumerate() {
        px[0] = s[i];
        px[1] = level[i];
        px[2] = basin[i];
        px[3] = slope[i];
    }
    Ok(GlobalState::new(StainState {
        state: Arc::new(state),
        guide: Arc::new(hfield),
    }))
}

fn eval_impl(ctx: &mut EvalCtx) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let p = ctx.p();
    let amount = p.float32("amount")?.clamp(0.0, 1.0);
    let stain_col = match preset_color(p.choice("preset")?) {
        Some(c) => c,
        None => p.color("stain_color")?,
    };
    let base_col = p.color("base_color")?;
    let salt_amt = p.float32("salt")?.clamp(0.0, 1.0);
    let salt_col = p.color("salt_color")?;
    let spacing = p.float32("ring_spacing")?.max(0.05);
    let rings = p.int("rings")?.clamp(1, 32) as u32;
    let crust_tan = tan_deg(p.angle_deg("crust_slope")?);
    let guide_m = p.float32("guide")?;
    let st = ctx
        .global::<StainState>()
        .ok_or_else(|| NodeError::Contract("weather.mineral_staining: no prepare state".into()))?;
    let (state, guide) = (st.state.clone(), st.guide.clone());
    let fine = values_on(input(ctx, "height")?, r);
    let base = ctx.field("color").map(|c| rgba_on(c, r));
    let up = jbu::upsample(&state, &guide, &fine, r, guide_m)?;
    ctx.cancelled()?;
    let ud = up.data();
    let w = r.w as usize;
    let pxf = r.px as f32;
    let mut color = Field::with_channels(FieldKind::Color, r, 4);
    let mut stain = Field::new(FieldKind::Mask, r);
    let mut salt = Field::new(FieldKind::Mask, r);
    par::for_rows_mut_n(&mut [&mut color, &mut stain, &mut salt], |rows, outs| {
        for (k, y) in rows.enumerate() {
            for x in 0..w {
                let i = y as usize * w + x;
                let v = &ud[i * 4..i * 4 + 4];
                let st = fmath::saturate(v[0]);
                let depth = if fine[i].is_finite() {
                    (v[1] - fine[i]).max(0.0)
                } else {
                    0.0
                };
                let sa = salt_at(v[2], depth, v[3], pxf, spacing, rings, crust_tan, salt_amt);
                let c0 = base.as_ref().map_or(base_col, |b| b[i]);
                let c1 = mix_rgb(c0, stain_col, amount * st);
                let c2 = mix_rgb(c1, salt_col, sa);
                let o = k * w + x;
                outs[0][o * 4..o * 4 + 4].copy_from_slice(&c2);
                outs[1][o] = st;
                outs[2][o] = sa;
            }
        }
    });
    ctx.cancelled()?;
    ctx.set("color", color);
    ctx.set("stain", stain);
    ctx.set("salt", salt);
    Ok(())
}

/// Mineral Staining.
pub struct MineralStaining;

impl Node for MineralStaining {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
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

    fn never() -> Result<(), NodeError> {
        Ok(())
    }

    #[test]
    fn presets_and_defaults() {
        for (id, _) in PRESETS {
            assert_eq!(preset_color(id).is_none(), *id == "custom");
        }
        let c = StainCfg::of(&Params::defaults(PARAMS)).unwrap();
        assert!(c.source_tan[0] < c.source_tan[1]);
        // carbonate is pale, manganese dark
        assert!(preset_color("carbonate").unwrap()[0] > 0.5);
        assert!(preset_color("manganese").unwrap()[0] < 0.05);
    }

    #[test]
    fn ring_profile() {
        assert!((ring(0.0, 2.0, 4, 0.0) - 1.0).abs() < 1e-6);
        assert!(ring(1.0, 2.0, 4, 0.0) < 0.01);
        assert!((ring(4.0, 2.0, 4, 0.0) - 1.0).abs() < 1e-6);
        assert_eq!(ring(20.0, 2.0, 4, 0.0), 0.0);
        assert_eq!(ring(-1.0, 2.0, 4, 0.0), 0.0);
        // coarse pixels: the mean everywhere
        assert!((ring(1.0, 2.0, 4, 1.0) - RING_MEAN).abs() < 1e-6);
        assert!((ring(0.0, 2.0, 4, 1.0) - RING_MEAN).abs() < 1e-6);
        // salt: crust on flats, nothing outside basins
        assert!(salt_at(1.0, 1.0, 0.0, 1.0, 2.0, 4, 0.05, 1.0) > 0.85);
        assert_eq!(salt_at(0.0, 1.0, 0.0, 1.0, 2.0, 4, 0.05, 1.0), 0.0);
        assert_eq!(salt_at(1.0, 1.0, 0.0, 1.0, 2.0, 4, 0.05, 0.0), 0.0);
        // deep floor: crust even on a slope
        assert!(salt_at(1.0, 20.0, 0.5, 1.0, 2.0, 4, 0.05, 1.0) > 0.85);
    }

    #[test]
    fn streak_kernel_checks_and_cancels() {
        let r = Region::on_grid(1.0, 0, 0, 16, 4);
        let src = vec![0.0f32; 64];
        let g = vec![[0.1f32, 0.0]; 64];
        let c = LineCfg {
            length_m: 10.0,
            width_m: 2.0,
            seed: 1,
        };
        assert!(streaks(&src, &g[..3], r, &c, never).is_err());
        let bad = LineCfg { width_m: 0.0, ..c };
        assert!(streaks(&src, &g, r, &bad, never).is_err());
        let big = Region::on_grid(1.0, 0, 0, 128, 128);
        let res = streaks(&vec![1.0; 16384], &vec![[0.1, 0.0]; 16384], big, &c, || {
            Err(NodeError::Cancelled)
        });
        assert!(matches!(res, Err(NodeError::Cancelled)));
        assert!(
            streaks(&src, &g, r, &c, never)
                .unwrap()
                .iter()
                .all(|v| *v == 0.0)
        );
        // sources at the east end run west (downhill) and fade
        let mut src = vec![0.0f32; 64];
        for y in 0..4 {
            for x in 13..16 {
                src[y * 16 + x] = 1.0;
            }
        }
        let s1 = streaks(&src, &g, r, &c, never).unwrap();
        let row_max = |x: usize| (0..4).map(|y| s1[y * 16 + x]).fold(0.0f32, f32::max);
        assert!(row_max(2) > 0.1 && row_max(2) < row_max(8) && row_max(8) < row_max(13));
        assert_eq!(bilinear(&[0.0, 1.0, 2.0, 3.0], 2, 2, 0.5, 0.5), 1.5);
        assert_eq!(bilinear(&[0.0, 1.0, 2.0, 3.0], 2, 2, 9.0, -1.0), 1.0);
    }

    #[test]
    fn basins_of_a_bowl() {
        let (w, h) = (21u32, 21u32);
        let z: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 - 10.0, (i / w) as f32 - 10.0);
                x * x + y * y
            })
            .collect();
        let (level, flag) = basins(&z, w, h, 1.0, 4.0).unwrap();
        let c = (10 * w + 10) as usize;
        assert_eq!(flag[c], 1.0);
        assert_eq!(level[c], 100.0); // the lowest rim cell (edge centre) is 100
        assert_eq!(flag[0], 0.0);
        let (_, none) = basins(&z, w, h, 1000.0, 0.0).unwrap();
        assert!(none.iter().all(|v| *v == 0.0));
        let (_, small) = basins(&z, w, h, 1.0, 1000.0).unwrap();
        assert!(small.iter().all(|v| *v == 0.0));
    }
}
