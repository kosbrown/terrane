//! `rock.branching_gullies`: Branching Gullies (plan 3.7, HL7). A multi-octave procedural
//! erosion filter: gully stripes run down the slopes, and at every finer scale they follow the
//! slopes of the coarser gullies as well, so small gullies branch off the walls of the big ones.
//!
//! No simulation: every pixel is computed on its own from the low-passed input gradient, so the
//! node is fast enough for previews. It does not keep the volume (Gully Carve does, at one scale).
//!
//! # Method
//!
//! Our own design on the stripe model of *phasor noise* (Tricard, Efremov, Zanni, Neyret,
//! Martínez, Lefebvre: "Procedural Phasor Noise", ACM Transactions on Graphics 38(4), SIGGRAPH
//! 2019). The licence check of the shader the plan names as a reference is recorded in
//! `docs/research/hl7-licence.md`; that shader was not read.
//!
//! 1. **Flow gradient.** The input height is low-passed with a Gaussian of `flow_scale` metres
//!    (on a world-aligned coarse level when the blur is wider than 8 pixels, see
//!    [`BranchOp::smooth_plan`]). Its gradient is the start of the *accumulated gradient* `G`.
//! 2. **One stripe set per octave.** Octave `k` has the spacing `spacing / 2^k` and the depth
//!    `depth * roughness^k`. At a pixel `x` the stripes run along `G` (downslope) and oscillate
//!    across it. Following the paper, the stripes are the angle of a sum of complex kernels:
//!    `P(x) = sum_j w_j(x) exp(i (2 pi u_j / spacing + phi_j))`, with random kernel centres and
//!    phases `phi_j` on a world-aligned cell grid, `u_j` the across-slope offset of `x` from
//!    centre `j`, and `w_j` a compact window that is `stretch` times longer along the slope than
//!    across it. The phase `phase = arg P(x)` has nearly uniform contrast (the point of phasor
//!    noise). Here every kernel uses the orientation of the evaluated pixel (the paper orients
//!    each kernel by its own centre); this keeps the filter pointwise.
//! 3. **Profile.** With `t = |phase| / pi` the cut is
//!    `o = (1/(s+1) - (1-t)^s) (s+1)/s` (`s` = sharpness): a V-shaped valley at `t = 0`, round
//!    ridges for `s > 1`, and mean zero over a uniform phase, so a faded octave leaves the mean
//!    height (resolution coherence). Near a phase singularity (`|P|` small against the expected
//!    `sqrt(sum w^2)`) the octave fades out, so the stripe ends are smooth.
//! 4. **Accumulate.** The octave adds `a o` to the height and [`FEEDBACK`] times its slope
//!    `a o'(phase) 2 pi / spacing` (across direction) to `G`, where `a` is the octave depth
//!    times the slope weight (above `min_slope`, from `G`), the anti-aliasing fade (spacing
//!    below about three pixels), the contrast weight and the mask. The slope of the window
//!    weights is left out (the paper's approximation of the phase gradient by the kernel
//!    frequency). The next, finer octave then orients its stripes along this new `G`: down the
//!    walls of the coarser gullies, so the gullies branch.
//!
//! The `gullies` output is the depth of the cut below the mean, `saturate(-carve / depth)`.

use std::f64::consts::{PI, TAU};
use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, InputPlan, InputRequest, Node};
use terrane_core::ops::blur::{self, LOD_UPSAMPLE_MARGIN};
use terrane_core::ops::hash::{hash, to_unit};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

use crate::common::{
    Cancel, centre, find, level_of, merge, metres, metres_log, number, offset_in, pick, seed_of,
};
use crate::gully::fade;

/// Spacing factor from one octave to the next finer one.
pub const OCTAVE_SPACING: f64 = 2.0;
/// Most octaves.
pub const MAX_OCTAVES: i64 = 8;
/// Half-width of a kernel window across the slope, in octave spacings.
const KERNEL_ACROSS: f64 = 1.0;
/// Most kernels per grid cell (the count is `ceil(stretch)`, which keeps the kernel cover of a
/// point at about `pi` for every stretch).
const MAX_KERNELS_PER_CELL: u32 = 6;
/// Contrast `|P| / sqrt(sum w^2)` at which an octave reaches full depth; below it the octave
/// fades out towards a phase singularity (the expected contrast of random phases is 1).
const CONTRAST_KNEE: f32 = 0.35;
/// The flow blur runs on a level where its sigma is at most this many pixels.
const SMOOTH_SIGMA_PX: f64 = 8.0;
/// Smallest accumulated slope with a defined direction (dimensionless, metres per metre).
const MIN_GRADIENT: f64 = 1e-9;
/// Share of an octave's slope that is fed back into the accumulated gradient. With the full
/// slope the finer gullies run straight down the coarse gully walls, at right angles to the
/// coarse gully (a herringbone look); with half of it they join it at an acute angle, as
/// tributaries do.
pub const FEEDBACK: f64 = 0.5;
/// Hash rounds per kernel: x, y and phase.
const ROUNDS_PER_KERNEL: u32 = 3;

const SALT_OCTAVE: u32 = 0x6267_0001;

static PARAMS: &[ParamSpec] = &[
    metres("depth", "Depth", (0.0, 500.0), (0.0, 60.0), 20.0)
        .group("Gullies")
        .mutation(0.2)
        .help("Depth of the largest gullies, in metres."),
    metres_log("spacing", "Spacing", (4.0, 10_000.0), (50.0, 2000.0), 400.0)
        .group("Gullies")
        .mutation(0.2)
        .help("Distance between neighbouring gullies of the largest set, in metres. Each finer set is half as wide."),
    ParamSpec::new(
        "octaves",
        "Octaves",
        ParamKind::Int {
            min: 1,
            max: MAX_OCTAVES,
            default: 4,
        },
    )
    .group("Gullies")
    .help("Number of gully sets, from the largest to finer and finer branches."),
    number("roughness", "Roughness", (0.0, 1.0), (0.2, 0.8), 0.5, Unit::None)
        .group("Gullies")
        .mutation(0.2)
        .help("Depth of each finer set as a part of the depth of the set before it."),
    number("stretch", "Stretch", (1.0, 6.0), (1.5, 5.0), 3.0, Unit::None)
        .group("Gullies")
        .mutation(0.2)
        .help("How far a gully runs straight down the slope before it bends or ends, as a multiple of its spacing."),
    number("sharpness", "Sharpness", (1.0, 4.0), (1.0, 3.0), 1.5, Unit::None)
        .group("Gullies")
        .help("Shape of the cut: 1 gives even V-shaped valleys and ridges, higher values narrow valleys between round ridges."),
    number("min_slope", "Min slope", (0.0, 60.0), (0.0, 40.0), 4.0, Unit::Degrees)
        .group("Slope")
        .help("Gullies start on ground steeper than this, in degrees."),
    number(
        "slope_feather",
        "Slope feather",
        (0.0, 45.0),
        (0.0, 20.0),
        8.0,
        Unit::Degrees,
    )
    .group("Slope")
    .help("The gullies grow to full depth over this many degrees above the min slope."),
    metres_log(
        "flow_scale",
        "Flow scale",
        (5.0, 5000.0),
        (30.0, 2000.0),
        300.0,
    )
    .group("Slope")
    .help("Size of the smoothing used to find the downslope direction of the largest gullies. Larger values give straighter gullies. A very large value can remove gullies, because the smoothed slope is then below Min slope."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Gullies")
        .help("Picks another random gully pattern."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Cuts branching gullies into the slopes at several sizes. Each finer set of gullies follows the slopes of the larger ones, so the small gullies branch off the big ones like eroded hillsides. Fast, without a simulation; the average height is not kept exactly.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("gullies", "Gullies", PortKind::Mask),
    ],
    locality: Locality::Pull,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 2000.0,
        mem_layers: 6,
    },
    ..NodeSpec::new("rock.branching_gullies", "Branching Gullies", "rock")
};

/// One stripe set.
#[derive(Clone, Copy, Debug)]
struct Octave {
    /// Distance between neighbouring gullies, metres.
    spacing: f64,
    /// Depth, metres.
    depth: f32,
    salt: u32,
}

/// The kernel layout of one octave: window half-widths and the cell grid, metres.
#[derive(Clone, Copy, Debug)]
struct Kernels {
    across: f64,
    along: f64,
    cell: f64,
    per_cell: u32,
}

/// The Branching Gullies model (parameters read once).
#[derive(Clone, Debug)]
pub struct BranchOp {
    pub depth: f32,
    pub stretch: f64,
    pub sharpness: f32,
    pub slope_deg: [f32; 2],
    pub flow_m: f64,
    seed: u64,
    octaves: Vec<Octave>,
}

/// The phasor of one octave at a point: its phase and its contrast weight.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Phasor {
    /// `arg P` in `[-pi, pi]`.
    phase: f64,
    /// Fade towards a phase singularity, 0..1.
    contrast: f32,
}

/// The stripe profile `o(phase)` and its derivative `do/dphase` for sharpness `s >= 1`.
#[inline]
fn profile(phase: f64, s: f32) -> (f32, f32) {
    let t = (phase.abs() / PI).min(1.0) as f32;
    let q = 1.0 - t;
    let norm = (s + 1.0) / s;
    let o = (1.0 / (s + 1.0) - fmath::powf(q, s)) * norm;
    let slope = (s + 1.0) * fmath::powf(q, s - 1.0) / PI as f32;
    (o, if phase < 0.0 { -slope } else { slope })
}

/// The slope weight of an accumulated gradient magnitude (metres per metre).
#[inline]
fn slope_weight(slope: f64, deg: [f32; 2]) -> f32 {
    let a = fmath::atan(slope as f32) * (180.0 / PI) as f32;
    let w = fmath::smoothstep(deg[0], deg[1], a);
    if w.is_nan() { 0.0 } else { w }
}

impl BranchOp {
    /// Read the parameters; `world_seed` is the world's seed (`ctx.seed()`).
    pub fn new(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let positive = |id: &str| -> Result<f64, NodeError> {
            let v = p.float(id)?;
            if v.is_finite() && v > 0.0 {
                Ok(v)
            } else {
                Err(NodeError::bad_param(id, "must be positive"))
            }
        };
        let spacing = positive("spacing")?;
        let stretch = positive("stretch")?.clamp(1.0, f64::from(MAX_KERNELS_PER_CELL));
        let sharpness = (positive("sharpness")? as f32).max(1.0);
        let flow_m = positive("flow_scale")?;
        let depth = p.float32("depth")?;
        if !depth.is_finite() {
            return Err(NodeError::bad_param("depth", "must be a number"));
        }
        let roughness = p.float32("roughness")?;
        let roughness = if roughness.is_finite() {
            roughness.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let count = p.int("octaves")?.clamp(1, MAX_OCTAVES) as u32;
        let octaves = (0..count)
            .map(|k| Octave {
                spacing: spacing / fmath::powi64(OCTAVE_SPACING, k as i32),
                depth: depth * fmath::powi(roughness, k as i32),
                salt: SALT_OCTAVE + k,
            })
            .collect();
        let s0 = p.float32("min_slope")?.clamp(0.0, 89.0);
        let feather = p.float32("slope_feather")?.max(0.0);
        Ok(Self {
            depth,
            stretch,
            sharpness,
            slope_deg: [s0, s0 + feather.max(1e-3)],
            flow_m,
            seed: seed_of(p, world_seed)?,
            octaves,
        })
    }

    /// The level and region of the height the flow blur reads for `r` (it gives the blurred
    /// height on `r` grown by one pixel). Level 0 is the exact Gaussian at `r`'s pixel size;
    /// above it the blur runs on the world-aligned level where its sigma is at most 8 pixels.
    pub fn smooth_plan(&self, r: Region) -> (u32, Region) {
        let out = r.expand_px(1);
        let sigma_px = self.flow_m / r.px;
        let mut lod = 0u32;
        while sigma_px / f64::from(1u32 << lod) > SMOOTH_SIGMA_PX && lod < 24 {
            lod += 1;
        }
        if lod == 0 {
            let halo = blur::gauss_taps(sigma_px).radius;
            return (0, out.expand_px(halo));
        }
        let f = 1u32 << lod;
        let halo = blur::gauss_taps(sigma_px / f64::from(f)).radius + LOD_UPSAMPLE_MARGIN;
        (lod, out.coarsen(f).expand_px(halo))
    }

    /// The input regions for the output region `out`: `height` on `out` and on the flow blur's
    /// region (one request per pixel size, the request's first), `mask` on `out`.
    pub fn plan(&self, out: Region) -> Vec<InputRequest> {
        let heights = merge(&[out, self.smooth_plan(out).1], out.px);
        let mut v: Vec<InputRequest> = heights
            .into_iter()
            .map(|region| InputRequest {
                input: "height",
                region,
                lod: level_of(region.px, out.px),
            })
            .collect();
        v.push(InputRequest {
            input: "mask",
            region: out,
            lod: 0,
        });
        v
    }

    /// The blurred height on `r` grown by one pixel.
    fn smoothed(&self, src: &[Arc<Field>], r: Region) -> Result<Field, NodeError> {
        let (lod, region) = self.smooth_plan(r);
        let s = pick(src, &region, "height")?;
        let out = r.expand_px(1);
        if lod == 0 {
            blur::gaussian(&s, out, self.flow_m)
        } else {
            blur::low_pass_lod(&s, out, self.flow_m)
        }
    }

    /// The kernel layout of an octave of spacing `spacing`.
    fn kernels(&self, spacing: f64) -> Kernels {
        let across = KERNEL_ACROSS * spacing;
        let along = across * self.stretch;
        Kernels {
            across,
            along,
            cell: along,
            per_cell: (self.stretch.ceil() as u32).clamp(1, MAX_KERNELS_PER_CELL),
        }
    }

    /// The phasor of octave `o` at world point `p` with unit vectors `across` and `along` (the
    /// stripes oscillate along `across`). Kernels live on a world-aligned grid of cells of the
    /// window's long half-width, so the 3 x 3 cells around `p` hold every kernel that reaches it.
    fn phasor(&self, o: &Octave, p: (f64, f64), across: (f64, f64), along: (f64, f64)) -> Phasor {
        let k = self.kernels(o.spacing);
        let cx = (p.0 / k.cell).floor() as i64;
        let cy = (p.1 / k.cell).floor() as i64;
        let (mut re, mut im, mut w2) = (0.0f64, 0.0f64, 0.0f64);
        for iy in cy - 1..=cy + 1 {
            for ix in cx - 1..=cx + 1 {
                for m in 0..k.per_cell {
                    let round = m * ROUNDS_PER_KERNEL;
                    let unit = |r: u32| f64::from(to_unit(hash(self.seed, o.salt, ix, iy, r)));
                    let dx = p.0 - (ix as f64 + unit(round)) * k.cell;
                    let dy = p.1 - (iy as f64 + unit(round + 1)) * k.cell;
                    let u = dx * across.0 + dy * across.1;
                    let v = dx * along.0 + dy * along.1;
                    let q = (u / k.across) * (u / k.across) + (v / k.along) * (v / k.along);
                    if q >= 1.0 {
                        continue;
                    }
                    let w = (1.0 - q) * (1.0 - q);
                    let (s, c) = fmath::sin_cos64(TAU * (u / o.spacing + unit(round + 2)));
                    re += w * c;
                    im += w * s;
                    w2 += w * w;
                }
            }
        }
        if w2 <= 0.0 {
            return Phasor {
                phase: 0.0,
                contrast: 0.0,
            };
        }
        let ratio = (fmath::hypot64(re, im) / w2.sqrt()) as f32;
        Phasor {
            phase: fmath::atan2_64(im, re),
            contrast: fmath::smoothstep(0.0, CONTRAST_KNEE, ratio),
        }
    }

    /// The carve (metres, around 0) at world point `p` from the low-passed gradient `g0` with
    /// mask value `mask`; `fades` holds each octave's anti-aliasing weight.
    fn carve_at(&self, p: (f64, f64), g0: (f64, f64), mask: f32, fades: &[f32]) -> f32 {
        let mut g = g0;
        let mut carve = 0.0f32;
        for (o, &fa) in self.octaves.iter().zip(fades) {
            if fa <= 0.0 || o.depth == 0.0 {
                continue;
            }
            let len = fmath::hypot64(g.0, g.1);
            if len < MIN_GRADIENT {
                continue;
            }
            let ws = slope_weight(len, self.slope_deg);
            if ws <= 0.0 {
                continue;
            }
            let along = (g.0 / len, g.1 / len);
            let across = (-along.1, along.0);
            let ph = self.phasor(o, p, across, along);
            let a = o.depth * fa * ws * mask * ph.contrast;
            if a == 0.0 {
                continue;
            }
            let (v, dv) = profile(ph.phase, self.sharpness);
            carve += a * v;
            let k = FEEDBACK * f64::from(a * dv) * TAU / o.spacing;
            g = (g.0 + k * across.0, g.1 + k * across.1);
        }
        carve
    }

    /// The node's result on `out`: the height and the `gullies` mask. `hs` holds the height
    /// regions of [`BranchOp::plan`], `mask` the mask on `out` (if connected).
    pub fn run(
        &self,
        hs: &[Arc<Field>],
        mask: Option<&Field>,
        out: Region,
        cancel: &Cancel,
    ) -> Result<(Field, Field), NodeError> {
        cancel.check()?;
        let h = find(hs, &out, "height")?;
        let [hx, hy] = offset_in(h, &out, "height")?;
        let mask = match mask {
            Some(m) => Some((m, offset_in(m, &out, "mask")?)),
            None => None,
        };
        let sm = self.smoothed(hs, out)?;
        cancel.check()?;
        let fades: Vec<f32> = self
            .octaves
            .iter()
            .map(|o| fade(o.spacing / out.px))
            .collect();
        let mut res = Field::new(FieldKind::Height, out).with_unit(Unit::Metres);
        let mut gul = Field::new(FieldKind::Mask, out);
        let w = out.w as usize;
        let sw = sm.region.w as usize;
        let sd = sm.data();
        let hc = h.channels as usize;
        let inv_depth = if self.depth > 0.0 {
            1.0 / self.depth
        } else {
            0.0
        };
        par::for_rows_mut_n(&mut [&mut res, &mut gul], |rows, bands| {
            for (k, y) in rows.enumerate() {
                if cancel.is_set() {
                    return;
                }
                let yy = y as usize;
                let hrow = &h.row(hy as u32 + y)[hx * hc..];
                let mrow = mask.map(|(m, [mx, my])| {
                    let c = m.channels as usize;
                    (&m.row(my as u32 + y)[mx * c..], c)
                });
                for x in 0..w {
                    let i = k * w + x;
                    // blurred height: pixel (x, y) of out is (x + 1, y + 1) of sm
                    let at = |xx: usize, yy: usize| f64::from(sd[yy * sw + xx]);
                    let gx = (at(x + 2, yy + 1) - at(x, yy + 1)) / (2.0 * out.px);
                    let gy = (at(x + 1, yy + 2) - at(x + 1, yy)) / (2.0 * out.px);
                    let mv = mrow.map_or(1.0, |(r, c)| fmath::saturate(r[x * c]));
                    let c = if mv > 0.0 {
                        self.carve_at(centre(&out, x, yy), (gx, gy), mv, &fades)
                    } else {
                        0.0
                    };
                    bands[0][i] = hrow[x * hc] + c;
                    bands[1][i] = fmath::saturate(-c * inv_depth);
                }
            }
        });
        cancel.check()?;
        Ok((res, gul))
    }
}

/// The Branching Gullies node.
pub struct BranchingGullies;

impl Node for BranchingGullies {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        match BranchOp::new(p, w.seed) {
            Ok(op) => InputPlan::Explicit(op.plan(out)),
            Err(_) => InputPlan::Explicit(
                ["height", "mask"]
                    .into_iter()
                    .map(|input| InputRequest {
                        input,
                        region: out,
                        lod: 0,
                    })
                    .collect(),
            ),
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let op = BranchOp::new(ctx.p(), ctx.seed())?;
        let out = ctx.region();
        let has_mask = ctx.field("mask").is_some();
        let mut hs = Vec::new();
        let mut mask = None;
        for q in op.plan(out) {
            match q.input {
                "height" => hs.push(ctx.fetch("height", q.region)?),
                "mask" if has_mask => mask = Some(ctx.fetch("mask", q.region)?),
                _ => {}
            }
        }
        let cancel = Cancel(ctx.cancel_handle());
        let (h, g) = op.run(&hs, mask.as_deref(), out, &cancel)?;
        ctx.set("height", h);
        ctx.set("gullies", g);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        // Rule 4: `gullies` is a line mask that the harness' 32/64 m pixels cannot resolve;
        // tests/nodes.rs checks `height` with the harness' set-up and `gullies` where the
        // gullies are resolved.
        ConformanceCfg {
            coherence_rms: None,
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::params::ParamValue;

    fn op(p: Params) -> BranchOp {
        BranchOp::new(&p, 3).unwrap()
    }

    /// Height fields on every planned region from `h(wx, wy)`.
    fn sources(o: &BranchOp, out: Region, h: impl Fn(f64, f64) -> f64) -> Vec<Arc<Field>> {
        o.plan(out)
            .into_iter()
            .filter(|q| q.input == "height")
            .map(|q| {
                let r = q.region;
                Arc::new(Field::from_fn(FieldKind::Height, r, |x, y, _| {
                    let (wx, wy) = centre(&r, x as usize, y as usize);
                    h(wx, wy) as f32
                }))
            })
            .collect()
    }

    /// A plane falling 0.3 m per metre to the east with a gentle bend.
    fn slope(wx: f64, wy: f64) -> f64 {
        1000.0 - 0.3 * wx + 20.0 * fmath::sin64(wy / 300.0)
    }

    #[test]
    fn profile_has_mean_zero_and_a_valley() {
        for s in [1.0f32, 1.5, 3.0] {
            let n = 20_000;
            let mean: f64 = (0..n)
                .map(|i| profile(-PI + TAU * (i as f64 + 0.5) / n as f64, s).0 as f64)
                .sum::<f64>()
                / n as f64;
            assert!(mean.abs() < 1e-3, "s {s}: {mean}");
            assert!((profile(0.0, s).0 + 1.0).abs() < 1e-6);
            assert!((profile(PI, s).0 - 1.0 / s).abs() < 1e-6);
            // the derivative matches a finite difference
            let (a, d) = profile(1.0, s);
            let (b, _) = profile(1.0 + 1e-4, s);
            assert!(((b - a) / 1e-4 - d).abs() < 1e-2, "s {s}");
        }
    }

    #[test]
    fn slope_weight_fades_in() {
        assert_eq!(slope_weight(0.0, [4.0, 12.0]), 0.0);
        assert_eq!(slope_weight(1.0, [4.0, 12.0]), 1.0);
        assert_eq!(slope_weight(f64::NAN, [4.0, 12.0]), 0.0);
    }

    #[test]
    fn smooth_plan_levels() {
        let o = op(Params::defaults(PARAMS)); // flow 300 m
        let (lod, reg) = o.smooth_plan(Region::on_grid(100.0, 0, 0, 10, 10));
        assert_eq!(lod, 0);
        assert_eq!(reg.px, 100.0);
        let (lod, reg) = o.smooth_plan(Region::on_grid(1.0, 0, 0, 10, 10));
        assert_eq!(lod, 6); // 300 / 64 = 4.7 px
        assert_eq!(reg.px, 64.0);
    }

    #[test]
    fn phasor_contrast_is_mostly_high_and_phase_uniform() {
        let o = op(Params::defaults(PARAMS));
        let oc = o.octaves[0];
        let mut hist = [0u32; 8];
        let mut low = 0;
        let n = 4000;
        for i in 0..n {
            let p = (i as f64 * 37.3, (i % 61) as f64 * 113.7);
            let ph = o.phasor(&oc, p, (0.0, 1.0), (1.0, 0.0));
            let b = (((ph.phase + PI) / TAU) * 8.0).clamp(0.0, 7.0) as usize;
            hist[b] += 1;
            if ph.contrast < 1.0 {
                low += 1;
            }
        }
        for h in hist {
            assert!(h > n / 16, "{hist:?}");
        }
        assert!(low < n / 4, "{low}");
    }

    #[test]
    fn gullies_run_downslope_and_flats_stay() {
        let o = op(Params::defaults(PARAMS)
            .with("octaves", ParamValue::Int(1))
            .with("spacing", ParamValue::Float(80.0))
            .with("flow_scale", ParamValue::Float(40.0)));
        let r = Region::on_grid(4.0, 0, 0, 128, 128);
        let hs = sources(&o, r, slope);
        let (f, g) = o.run(&hs, None, r, &Cancel::default()).unwrap();
        let h = pick(&hs, &r, "height").unwrap();
        let d = |x: u32, y: u32| f.get(x, y, 0).unwrap() - h.get(x, y, 0).unwrap();
        let (mut ax, mut ay) = (0.0f64, 0.0f64);
        for y in 1..127 {
            for x in 1..127 {
                ax += (d(x + 1, y) - d(x, y)).abs() as f64;
                ay += (d(x, y + 1) - d(x, y)).abs() as f64;
            }
        }
        assert!(ay > 2.0 * ax, "across {ay} along {ax}");
        assert!(g.data().iter().any(|&v| v > 0.9));
        assert!(f.all_finite() && g.all_finite());
        let flat: Vec<Arc<Field>> = hs
            .iter()
            .map(|f| Arc::new(Field::filled(FieldKind::Height, f.region, 50.0)))
            .collect();
        let (f2, g2) = o.run(&flat, None, r, &Cancel::default()).unwrap();
        assert!(f2.data().iter().all(|&v| v == 50.0));
        assert!(g2.data().iter().all(|&v| v == 0.0));
    }

    #[test]
    fn finer_octaves_follow_the_coarse_gully_walls() {
        // With the gully walls fed back, the second octave's stripes turn away from the plain
        // downslope direction; without (depth of octave 0 = 0) they stay along it.
        let base = Params::defaults(PARAMS)
            .with("octaves", ParamValue::Int(2))
            .with("spacing", ParamValue::Float(200.0))
            .with("depth", ParamValue::Float(40.0))
            .with("flow_scale", ParamValue::Float(40.0));
        let o = op(base);
        let mut turned = 0;
        let n = 2000;
        for i in 0..n {
            let p = (i as f64 * 7.31, (i % 97) as f64 * 11.3);
            let g0 = (-0.3, 0.0);
            let only_fine = o.carve_at(p, g0, 1.0, &[0.0, 1.0]);
            let both = o.carve_at(p, g0, 1.0, &[1.0, 1.0]);
            let coarse = o.carve_at(p, g0, 1.0, &[1.0, 0.0]);
            if ((both - coarse) - only_fine).abs() > 0.5 {
                turned += 1;
            }
        }
        assert!(turned > n / 4, "{turned}");
    }

    #[test]
    fn coarse_pixels_fade_every_octave() {
        let o = op(Params::defaults(PARAMS).with("spacing", ParamValue::Float(100.0)));
        let r = Region::on_grid(128.0, 0, 0, 16, 16);
        let hs = sources(&o, r, slope);
        let (f, g) = o.run(&hs, None, r, &Cancel::default()).unwrap();
        assert!(f.bits_eq(&pick(&hs, &r, "height").unwrap()));
        assert!(g.data().iter().all(|&v| v == 0.0));
    }

    #[test]
    fn tiles_agree_with_the_whole_and_the_mask_limits_the_change() {
        let o = op(Params::defaults(PARAMS).with("spacing", ParamValue::Float(120.0)));
        let out = Region::on_grid(2.0, -10, 3, 160, 120);
        let c = Cancel::default();
        let (whole, gw) = o.run(&sources(&o, out, slope), None, out, &c).unwrap();
        let part = Region::on_grid(2.0, 37, 21, 50, 61);
        let (tile, gt) = o.run(&sources(&o, part, slope), None, part, &c).unwrap();
        assert!(whole.crop(&part).unwrap().bits_eq(&tile));
        assert!(gw.crop(&part).unwrap().bits_eq(&gt));
        let zero = Field::filled(FieldKind::Mask, out, 0.0);
        let hs = sources(&o, out, slope);
        let (masked, gm) = o.run(&hs, Some(&zero), out, &c).unwrap();
        assert!(masked.bits_eq(&pick(&hs, &out, "height").unwrap()));
        assert!(gm.data().iter().all(|&v| v == 0.0));
    }

    #[test]
    fn bad_params_are_errors() {
        let p = Params::defaults(PARAMS).with("spacing", ParamValue::Float(0.0));
        assert!(BranchOp::new(&p, 1).is_err());
        let p = Params::defaults(PARAMS).with("depth", ParamValue::Float(f64::NAN));
        assert!(BranchOp::new(&p, 1).is_err());
        let plan = BranchingGullies.input_regions(
            &Params::new(),
            Region::on_grid(1.0, 0, 0, 4, 4),
            &WorldInfo::default(),
        );
        assert!(matches!(plan, InputPlan::Explicit(v) if v.len() == 2));
    }

    #[test]
    fn cancel_stops() {
        let o = op(Params::defaults(PARAMS));
        let r = Region::on_grid(4.0, 0, 0, 64, 64);
        let hs = sources(&o, r, slope);
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
        assert!(matches!(
            o.run(&hs, None, r, &Cancel(Some(flag))),
            Err(NodeError::Cancelled)
        ));
    }
}
