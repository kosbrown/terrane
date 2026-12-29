//! `rock.gully_carve`: Gully Carve (plan 3.7). Cuts parallel gullies and rills down slopes and
//! keeps the average height with `ops::volume`.
//!
//! # Method
//!
//! 1. **Flow direction.** The input height is low-passed with a Gaussian of `flow_scale` metres
//!    (on a world-aligned coarse level when the blur is wider than 8 pixels, see
//!    [`GullyOp::smooth_plan`]); its gradient gives the downslope direction and the slope.
//! 2. **Stretched noise, two phase-shifted samples.** The direction (taken modulo 180 degrees)
//!    falls between two of [`BINS`] fixed directions. For each of the two the world position is
//!    rotated into that frame and a gradient noise is sampled with the across-slope axis at the
//!    gully spacing and the downslope axis `stretch` times longer, so the noise is drawn out
//!    along the slope. The two samples are blended by the angle (a smoothed weight), so the
//!    pattern follows the curving slope without the shear a single rotating frame would give.
//!    A low-frequency isotropic noise bends the gullies sideways (`meander`).
//! 3. **Profile.** A gully lies where the noise crosses zero: `g = max(0, 1 - |n| / width)^sharpness`.
//!    Rills (`rills` finer sets) repeat this at 1/2.5 of the spacing and 0.4 of the depth.
//! 4. **Carve.** `c = depth * w_slope * sum_o a_o fade_o (g_o - mean g)`: `w_slope` fades the
//!    gullies in above `min_slope`; `fade_o` fades a set out when its spacing is below about
//!    three pixels (anti-aliasing), and because the carve is taken about the mean of the
//!    profile, a faded set leaves its mean behind (zero), so coarse and fine views agree.
//!    The candidate is `F = h - c`.
//! 5. **Volume.** `d = mask * strength * (F - h)` and `out = h + d - LP_keep(d)`
//!    (`ops::volume::preserve`, or `preserve_lod` with the change computed again on the coarse
//!    level when `keep_scale` is above 48 pixels). The mean height is kept with a painted mask
//!    too.
//!
//! The `gullies` output is the gully pattern (0..1) times the slope weight and the mask.

use std::f64::consts::PI;
use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, InputPlan, InputRequest, Node};
use terrane_core::noise::fbm::Basis;
use terrane_core::noise::value::{KeyHash, NoiseKey};
use terrane_core::ops::blur::{self, LOD_UPSAMPLE_MARGIN, LowPassPlan};
use terrane_core::ops::{fmath, par, pyramid, volume};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

use crate::common::{
    Cancel, centre, find, lattice, level_of, merge, metres, metres_log, number, offset_in, pick,
    seed_of,
};

/// Number of fixed directions over 180 degrees.
pub const BINS: usize = 16;
/// Spacing factor from one gully set to the next finer one.
pub const RILL_SPACING: f64 = 2.5;
/// Depth factor from one gully set to the next finer one.
pub const RILL_DEPTH: f32 = 0.4;
/// Levels of supersampling of the coarse change of the volume rule (as in the surface pack).
pub const SUPERSAMPLE: u32 = 2;
/// The direction blur runs on a level where its sigma is at most this many pixels.
const SMOOTH_SIGMA_PX: f64 = 8.0;

const SALT_GULLY: u32 = 0x6C75_0001;
const SALT_MEANDER: u32 = 0x6C75_0101;

static PARAMS: &[ParamSpec] = &[
    metres("depth", "Depth", (0.0, 200.0), (0.0, 30.0), 8.0)
        .group("Gullies")
        .mutation(0.2)
        .help("Depth of the main gullies, in metres."),
    metres_log("spacing", "Spacing", (2.0, 2000.0), (10.0, 300.0), 120.0)
        .group("Gullies")
        .mutation(0.2)
        .help("Distance between neighbouring gullies, in metres."),
    number("stretch", "Stretch", (1.0, 12.0), (2.0, 8.0), 5.0, Unit::None)
        .group("Gullies")
        .mutation(0.2)
        .help("How long the gullies are along the slope, as a multiple of the spacing."),
    number("width", "Width", (0.05, 0.8), (0.1, 0.5), 0.25, Unit::None)
        .group("Gullies")
        .mutation(0.2)
        .help("Width of a gully as a part of the spacing."),
    number("sharpness", "Sharpness", (0.5, 4.0), (0.8, 3.0), 1.5, Unit::None)
        .group("Gullies")
        .help("Shape of the cut: low values give round gullies, high values sharp V cuts."),
    ParamSpec::new(
        "rills",
        "Rills",
        ParamKind::Int {
            min: 0,
            max: 3,
            default: 1,
        },
    )
    .group("Gullies")
    .help("Number of finer sets of small gullies between the main ones."),
    number("meander", "Meander", (0.0, 1.0), (0.0, 1.0), 0.3, Unit::None)
        .group("Gullies")
        .mutation(0.2)
        .help("How much the gullies bend sideways."),
    number("min_slope", "Min slope", (0.0, 60.0), (0.0, 40.0), 8.0, Unit::Degrees)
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
        (30.0, 1000.0),
        150.0,
    )
    .group("Slope")
    .help("Size of the smoothing used to find the downslope direction. Larger values give straighter gullies. A very large value can remove gullies, because the smoothed slope is then below Min slope."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Gullies")
        .help("Picks another random gully pattern."),
    number("strength", "Strength", (0.0, 2.0), (0.0, 1.0), 1.0, Unit::None)
        .group("Volume")
        .mutation(0.2)
        .help("How much of the change is applied. 0 leaves the height as it is."),
    metres_log(
        "keep_scale",
        "Keep scale",
        (1.0, 100_000.0),
        (50.0, 5000.0),
        400.0,
    )
    .group("Volume")
    .help("The removed material is put back over areas of about this size, so the average height is kept."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Cuts gullies and small rills down the slopes. The gullies follow the downslope direction and fade out on flat ground. The material is spread back nearby, so the average height is kept.",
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
        ns_per_px: 1500.0,
        mem_layers: 8,
    },
    // Volume rule: the Output-adjust group (HL18) would break it.
    output_adjust: false,
    ..NodeSpec::new("rock.gully_carve", "Gully Carve", "rock")
};

/// One gully set (main gullies or a rill set).
#[derive(Clone, Copy, Debug)]
struct Set {
    spacing: f64,
    amp: f32,
    kh: KeyHash,
}

/// The Gully Carve model (parameters read once).
#[derive(Clone, Debug)]
pub struct GullyOp {
    pub depth: f32,
    pub spacing: f64,
    pub stretch: f64,
    pub width: f32,
    pub sharpness: f32,
    pub meander: f32,
    pub slope_deg: [f32; 2],
    pub flow_m: f64,
    pub strength: f32,
    pub keep_m: f64,
    /// Mean of the profile over the noise (estimated once, deterministic).
    pub mean_g: f32,
    sets: Vec<Set>,
    meander_kh: KeyHash,
    /// `(cos, sin)` of the fixed directions.
    dirs: [(f64, f64); BINS],
}

/// The profile of a gully at noise value `n`.
#[inline]
fn profile(n: f32, width: f32, sharpness: f32) -> f32 {
    let t = (1.0 - n.abs() / width).max(0.0);
    if t <= 0.0 {
        0.0
    } else {
        fmath::powf(t, sharpness)
    }
}

/// Anti-aliasing weight of a set with `spacing_px` pixels between gullies.
#[inline]
pub fn fade(spacing_px: f64) -> f32 {
    if !spacing_px.is_finite() {
        return 0.0;
    }
    fmath::smoothstep(2.5, 5.0, spacing_px as f32)
}

impl GullyOp {
    /// Read the parameters; `world_seed` is the world's seed (`ctx.seed()`).
    pub fn new(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let positive = |id: &str, v: f64| -> Result<f64, NodeError> {
            if v.is_finite() && v > 0.0 {
                Ok(v)
            } else {
                Err(NodeError::bad_param(id, "must be positive"))
            }
        };
        let spacing = positive("spacing", p.float("spacing")?)?;
        let stretch = positive("stretch", p.float("stretch")?)?.max(1.0);
        let width = positive("width", p.float("width")?)? as f32;
        let sharpness = positive("sharpness", p.float("sharpness")?)? as f32;
        let flow_m = positive("flow_scale", p.float("flow_scale")?)?;
        let keep_m = positive("keep_scale", p.float("keep_scale")?)?;
        let depth = p.float32("depth")?;
        if !depth.is_finite() {
            return Err(NodeError::bad_param("depth", "must be a number"));
        }
        let rills = p.int("rills")?.clamp(0, 3) as u32;
        let s0 = p.float32("min_slope")?.clamp(0.0, 89.0);
        let feather = p.float32("slope_feather")?.max(0.0);
        let seed = seed_of(p, world_seed)?;
        let sets = (0..=rills)
            .map(|o| Set {
                spacing: spacing / fmath::powi64(RILL_SPACING, o as i32),
                amp: fmath::powi(RILL_DEPTH, o as i32),
                kh: KeyHash::new(NoiseKey::new(seed, SALT_GULLY + o)),
            })
            .collect();
        let mut dirs = [(1.0, 0.0); BINS];
        for (k, d) in dirs.iter_mut().enumerate() {
            let (s, c) = fmath::sin_cos64(PI * k as f64 / BINS as f64);
            *d = (c, s);
        }
        let strength = p.float32("strength")?;
        let mut op = Self {
            depth,
            spacing,
            stretch,
            width,
            sharpness,
            meander: p.float32("meander")?.clamp(0.0, 1.0),
            slope_deg: [s0, s0 + feather.max(1e-3)],
            flow_m,
            strength: if strength.is_finite() { strength } else { 0.0 },
            keep_m,
            mean_g: 0.0,
            sets,
            meander_kh: KeyHash::new(NoiseKey::new(seed, SALT_MEANDER)),
            dirs,
        };
        op.mean_g = op.estimate_mean();
        Ok(op)
    }

    /// Mean of the profile of the basis noise: 256 x 256 samples on a lattice with irrational
    /// steps (the same for every seed, so the estimate does not depend on it).
    fn estimate_mean(&self) -> f32 {
        let kh = KeyHash::new(NoiseKey::new(0x0123_4567_89AB_CDEF, SALT_GULLY));
        let n = 256;
        let mut sum = 0.0f64;
        for j in 0..n {
            for i in 0..n {
                let u = i as f64 * 0.618_033_988_7 + 0.25;
                let v = j as f64 * 0.754_877_666_2 + 0.5;
                let s = Basis::Gradient.sample_h(&kh, &lattice(u, v));
                sum += profile(s.v, self.width, self.sharpness) as f64;
            }
        }
        (sum / (n * n) as f64) as f32
    }

    /// The level and region of the height the direction blur reads for `r` (it gives the blurred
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
        let halo = blur::gauss_taps(sigma_px / f as f64).radius + LOD_UPSAMPLE_MARGIN;
        (lod, out.coarsen(f).expand_px(halo))
    }

    /// The height regions the candidate on `r` reads.
    pub fn needs(&self, r: Region) -> [Region; 2] {
        [r, self.smooth_plan(r).1]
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

    /// The candidate `F = h - c` and the gully pattern on `r`, from the height fields `src`
    /// (covering [`GullyOp::needs`]). `detail_px` sets the anti-aliasing.
    pub fn candidate(
        &self,
        src: &[Arc<Field>],
        r: Region,
        detail_px: f64,
        cancel: &Cancel,
    ) -> Result<(Field, Field), NodeError> {
        cancel.check()?;
        let h = find(src, &r, "height")?;
        let [hx, hy] = offset_in(h, &r, "height")?;
        let hs = self.smoothed(src, r)?;
        cancel.check()?;
        let mut f = Field::new(FieldKind::Height, r).with_unit(Unit::Metres);
        let mut g = Field::new(FieldKind::Mask, r);
        let w = r.w as usize;
        let sw = hs.region.w as usize;
        let hc = h.channels as usize;
        let fades: Vec<f32> = self
            .sets
            .iter()
            .map(|s| fade(s.spacing / detail_px))
            .collect();
        let amp_sum: f32 = self.sets.iter().map(|s| s.amp).sum();
        let to_deg = (180.0 / PI) as f32;
        par::for_rows_mut_n(&mut [&mut f, &mut g], |rows, bands| {
            if cancel.is_set() {
                return;
            }
            for (k, y) in rows.enumerate() {
                let yy = y as usize;
                let hrow = &h.row(hy as u32 + y)[hx * hc..];
                let sd = hs.data();
                for x in 0..w {
                    let i = k * w + x;
                    let h0 = hrow[x * hc];
                    // blurred height: pixel (x, y) of r is (x + 1, y + 1) of hs
                    let at = |xx: usize, yy: usize| sd[yy * sw + xx];
                    let gx = (at(x + 2, yy + 1) - at(x, yy + 1)) as f64 / (2.0 * r.px);
                    let gy = (at(x + 1, yy + 2) - at(x + 1, yy)) as f64 / (2.0 * r.px);
                    let s = fmath::hypot64(gx, gy) as f32;
                    let deg = fmath::atan(s) * to_deg;
                    let ws = fmath::smoothstep(self.slope_deg[0], self.slope_deg[1], deg);
                    if ws.is_nan() || ws <= 0.0 {
                        bands[0][i] = h0;
                        bands[1][i] = 0.0;
                        continue;
                    }
                    if fades.iter().all(|&a| a <= 0.0) {
                        bands[0][i] = h0;
                        bands[1][i] = ws * self.mean_g;
                        continue;
                    }
                    let dir = direction_bins(gx, gy);
                    let p = centre(&r, x, yy);
                    let (c, pat) = self.gully_at(p, self.meander_offset(p), dir, &fades);
                    bands[0][i] = h0 - self.depth * ws * c;
                    bands[1][i] = (ws * pat / amp_sum).clamp(0.0, 1.0);
                }
            }
        });
        cancel.check()?;
        Ok((f, g))
    }

    /// The meander shift across the gullies at world point `p`, metres.
    fn meander_offset(&self, p: (f64, f64)) -> f64 {
        let meander_m = self.meander as f64 * self.spacing;
        let period = self.spacing * self.stretch;
        if meander_m > 0.0 {
            let l = lattice(p.0 / period, p.1 / period);
            meander_m * Basis::Gradient.sample_h(&self.meander_kh, &l).v as f64
        } else {
            0.0
        }
    }

    /// The cut `c` (around 0) and the pattern sum of all sets at world point `p`, with meander
    /// shift `m`, blending the gullies of the two nearest direction bins.
    fn gully_at(&self, p: (f64, f64), m: f64, dir: DirBlend, fades: &[f32]) -> (f32, f32) {
        let (px, py) = p;
        let mut c = 0.0f32;
        let mut pat = 0.0f32;
        for (set, &fa) in self.sets.iter().zip(fades) {
            if fa <= 0.0 {
                pat += set.amp * self.mean_g;
                continue;
            }
            let sample = |kb: usize| {
                let (cs, sn) = self.dirs[kb];
                let along = px * cs + py * sn;
                let across = -px * sn + py * cs + m;
                let l = lattice(across / set.spacing, along / (set.spacing * self.stretch));
                let n = Basis::Gradient.sample_h(&set.kh, &l).v;
                profile(n, self.width, self.sharpness)
            };
            let gp = if dir.t <= 0.0 {
                sample(dir.k0)
            } else if dir.t >= 1.0 {
                sample(dir.k1)
            } else {
                fmath::lerp(sample(dir.k0), sample(dir.k1), dir.t)
            };
            c += set.amp * fa * (gp - self.mean_g);
            pat += set.amp * (fa * gp + (1.0 - fa) * self.mean_g);
        }
        (c, pat)
    }

    /// The region on which the coarse change of the volume rule is computed.
    fn supersampled(region: Region, lod: u32) -> Region {
        region.refine(1 << SUPERSAMPLE.min(lod))
    }

    /// The input regions for the output region `out`: `height` and `mask`, one region per
    /// pixel size, the request's pixel size first.
    pub fn plan(&self, out: Region) -> Vec<InputRequest> {
        let (hs, ms) = match volume::plan(self.keep_m, out) {
            LowPassPlan::Exact { region, .. } => (self.needs(region).to_vec(), vec![region]),
            LowPassPlan::Lod { lod, region } => {
                let rs = Self::supersampled(region, lod);
                let mut h = self.needs(out).to_vec();
                h.extend(self.needs(rs));
                (h, vec![out, rs])
            }
        };
        let mut v = Vec::new();
        for (input, list) in [("height", merge(&hs, out.px)), ("mask", merge(&ms, out.px))] {
            for region in list {
                v.push(InputRequest {
                    input,
                    region,
                    lod: level_of(region.px, out.px),
                });
            }
        }
        v
    }

    /// The masked change `d` on `r` and the gully pattern there (times the mask).
    fn delta(
        &self,
        hs: &[Arc<Field>],
        ms: &[Arc<Field>],
        r: Region,
        detail_px: f64,
        cancel: &Cancel,
    ) -> Result<(Field, Field), NodeError> {
        let (cand, mut pat) = self.candidate(hs, r, detail_px, cancel)?;
        let h = pick(hs, &r, "height")?;
        let mask = if ms.is_empty() {
            None
        } else {
            Some(pick(ms, &r, "mask")?)
        };
        let d = volume::masked_delta(&h, &cand, mask.as_ref(), None, self.strength)?;
        if let Some(m) = &mask {
            for (p, &mv) in pat.data_mut().iter_mut().zip(m.data()) {
                *p *= fmath::saturate(mv);
            }
        }
        Ok((d, pat))
    }

    /// The node's result on `out`: the height and the `gullies` pattern. `hs` and `ms` hold the
    /// regions of [`GullyOp::plan`] (`ms` empty without a mask).
    pub fn run(
        &self,
        hs: &[Arc<Field>],
        ms: &[Arc<Field>],
        out: Region,
        cancel: &Cancel,
    ) -> Result<(Field, Field), NodeError> {
        let h = pick(hs, &out, "height")?;
        let (res, pat) = match volume::plan(self.keep_m, out) {
            LowPassPlan::Exact { region, .. } => {
                let (d, pat) = self.delta(hs, ms, region, out.px, cancel)?;
                cancel.check()?;
                (volume::preserve(&h, &d, out, self.keep_m)?, pat.crop(&out)?)
            }
            LowPassPlan::Lod { lod, region } => {
                let (d, pat) = self.delta(hs, ms, out, out.px, cancel)?;
                let rs = Self::supersampled(region, lod);
                let (ds, _) = self.delta(hs, ms, rs, rs.px, cancel)?;
                cancel.check()?;
                let dc = pyramid::downsample(&ds, 1 << SUPERSAMPLE.min(lod))?;
                (volume::preserve_lod(&h, &d, &dc, out, self.keep_m)?, pat)
            }
        };
        Ok((res.with_unit(Unit::Metres), pat))
    }

    /// The masked change `d` on `out` before the high-pass (the scale of the volume accuracy).
    pub fn change(
        &self,
        hs: &[Arc<Field>],
        ms: &[Arc<Field>],
        out: Region,
        cancel: &Cancel,
    ) -> Result<Field, NodeError> {
        self.delta(hs, ms, out, out.px, cancel).map(|(d, _)| d)
    }
}

/// The Gully Carve node.
pub struct GullyCarve;

impl Node for GullyCarve {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        match GullyOp::new(p, w.seed) {
            Ok(op) => InputPlan::Explicit(op.plan(out)),
            Err(_) => InputPlan::Explicit(vec![
                InputRequest {
                    input: "height",
                    region: out,
                    lod: 0,
                },
                InputRequest {
                    input: "mask",
                    region: out,
                    lod: 0,
                },
            ]),
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let op = GullyOp::new(ctx.p(), ctx.seed())?;
        let out = ctx.region();
        let has_mask = ctx.field("mask").is_some();
        let mut hs = Vec::new();
        let mut ms = Vec::new();
        for q in op.plan(out) {
            match q.input {
                "height" => hs.push(ctx.fetch("height", q.region)?),
                "mask" if has_mask => ms.push(ctx.fetch("mask", q.region)?),
                _ => {}
            }
        }
        let cancel = Cancel(ctx.cancel_handle());
        let (h, g) = op.run(&hs, &ms, out, &cancel)?;
        ctx.set("height", h);
        ctx.set("gullies", g);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        // Rule 4: `gullies` is a line mask that the harness' 32/64 m pixels cannot resolve;
        // tests/nodes.rs checks `height` with the harness' set-up and `gullies` where the
        // gullies are resolved.
        ConformanceCfg {
            volume: true,
            coherence_rms: None,
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }
}

/// The gully direction of a pixel as a blend of two of the [`BINS`] direction bins.
#[derive(Clone, Copy, Debug)]
struct DirBlend {
    k0: usize,
    k1: usize,
    /// Weight of bin `k1`.
    t: f32,
}

/// Inside a direction bin, the blend to the next bin runs between these shares of the bin
/// width, so most of a bin uses one direction only.
const BIN_BLEND: (f32, f32) = (0.2, 0.8);

/// The direction bins of the downhill direction for gradient `(gx, gy)` (directions modulo
/// 180 degrees).
fn direction_bins(gx: f64, gy: f64) -> DirBlend {
    let bin_w = PI / BINS as f64;
    let mut ang = fmath::atan2_64(-gy, -gx);
    if ang < 0.0 {
        ang += PI;
    }
    let b = (ang / bin_w).clamp(0.0, BINS as f64);
    let b0 = b.floor();
    let t = fmath::smoothstep(BIN_BLEND.0, BIN_BLEND.1, (b - b0) as f32);
    let k0 = (b0 as usize) % BINS;
    DirBlend {
        k0,
        k1: (k0 + 1) % BINS,
        t,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::params::ParamValue;

    fn op(p: Params) -> GullyOp {
        GullyOp::new(&p, 3).unwrap()
    }

    /// A tilted plane (slope 0.3 down to the east) with a gentle bend, on every planned region.
    fn sources(o: &GullyOp, out: Region, mask: bool) -> (Vec<Arc<Field>>, Vec<Arc<Field>>) {
        sources_with(o, out, mask, |wx, wy| {
            1000.0 - 0.3 * wx + 20.0 * fmath::sin64(wy / 300.0)
        })
    }

    /// A hill of radius 200 m and 200 m height at (640, 640) on a plain (compact change).
    fn hill(wx: f64, wy: f64) -> f64 {
        let d2 = ((wx - 640.0) * (wx - 640.0) + (wy - 640.0) * (wy - 640.0)) / (200.0 * 200.0);
        let q = (1.0 - d2).max(0.0);
        300.0 + 200.0 * q * q
    }

    fn sources_with(
        o: &GullyOp,
        out: Region,
        mask: bool,
        h: impl Fn(f64, f64) -> f64,
    ) -> (Vec<Arc<Field>>, Vec<Arc<Field>>) {
        let mut hs = Vec::new();
        let mut ms = Vec::new();
        for q in o.plan(out) {
            let r = q.region;
            let f = if q.input == "height" {
                Field::from_fn(FieldKind::Height, r, |x, y, _| {
                    let (wx, wy) = centre(&r, x as usize, y as usize);
                    h(wx, wy) as f32
                })
            } else {
                Field::from_fn(FieldKind::Mask, r, |x, y, _| {
                    let (wx, wy) = centre(&r, x as usize, y as usize);
                    if fmath::hypot64(wx - 680.0, wy - 600.0) < 120.0 {
                        1.0
                    } else {
                        0.0
                    }
                })
            };
            if q.input == "height" {
                hs.push(Arc::new(f));
            } else if mask {
                ms.push(Arc::new(f));
            }
        }
        (hs, ms)
    }

    #[test]
    fn profile_and_fade() {
        assert_eq!(profile(0.0, 0.25, 1.5), 1.0);
        assert_eq!(profile(0.3, 0.25, 1.5), 0.0);
        assert!((profile(0.125, 0.25, 1.0) - 0.5).abs() < 1e-6);
        assert_eq!(fade(1.0), 0.0);
        assert_eq!(fade(10.0), 1.0);
        assert_eq!(fade(f64::NAN), 0.0);
    }

    #[test]
    fn mean_estimate_is_stable_and_in_range() {
        let a = op(Params::defaults(PARAMS));
        let b = op(Params::defaults(PARAMS).with("seed", ParamValue::Seed(99)));
        assert_eq!(a.mean_g, b.mean_g);
        assert!(a.mean_g > 0.02 && a.mean_g < 0.5, "{}", a.mean_g);
        // The estimate agrees with an independent sample of the real key within 3 %.
        let kh = a.sets[0].kh;
        let mut s = 0.0f64;
        let n = 300;
        for j in 0..n {
            for i in 0..n {
                let l = lattice(i as f64 * 0.414_213_56 + 7.0, j as f64 * 0.302_775_6 - 3.0);
                s += profile(Basis::Gradient.sample_h(&kh, &l).v, a.width, a.sharpness) as f64;
            }
        }
        let m = s / (n * n) as f64;
        assert!((m - a.mean_g as f64).abs() < 0.03 * m, "{m} {}", a.mean_g);
    }

    #[test]
    fn smooth_plan_levels() {
        let o = op(Params::defaults(PARAMS)); // flow 150 m
        let (lod, reg) = o.smooth_plan(Region::on_grid(100.0, 0, 0, 10, 10));
        assert_eq!(lod, 0);
        assert_eq!(reg.px, 100.0);
        let (lod, reg) = o.smooth_plan(Region::on_grid(1.0, 0, 0, 10, 10));
        assert_eq!(lod, 5); // 150 / 32 = 4.7 px
        assert_eq!(reg.px, 32.0);
        assert!(reg.contains_region(&Region::on_grid(1.0, -1, -1, 12, 12).coarsen(32)));
    }

    #[test]
    fn gullies_run_downslope_and_flats_stay() {
        let o = op(Params::defaults(PARAMS).with("rills", ParamValue::Int(0)));
        let r = Region::on_grid(4.0, 0, 0, 128, 128);
        let (hs, _) = sources(&o, r, false);
        let (f, g) = o.candidate(&hs, r, 4.0, &Cancel::default()).unwrap();
        let h = pick(&hs, &r, "height").unwrap();
        // Along the slope (x, downslope to the east) the change varies slowly; across it fast.
        let d = |x: u32, y: u32| f.get(x, y, 0).unwrap() - h.get(x, y, 0).unwrap();
        let (mut ax, mut ay) = (0.0f64, 0.0f64);
        for y in 1..127 {
            for x in 1..127 {
                ax += (d(x + 1, y) - d(x, y)).abs() as f64;
                ay += (d(x, y + 1) - d(x, y)).abs() as f64;
            }
        }
        assert!(ay > 2.5 * ax, "across {ay} along {ax}");
        assert!(g.data().iter().any(|&v| v > 0.9));
        // A flat plane gets no change.
        let flat: Vec<Arc<Field>> = hs
            .iter()
            .map(|f| Arc::new(Field::filled(FieldKind::Height, f.region, 50.0)))
            .collect();
        let (f2, g2) = o.candidate(&flat, r, 4.0, &Cancel::default()).unwrap();
        assert!(f2.data().iter().all(|&v| v == 50.0));
        assert!(g2.data().iter().all(|&v| v == 0.0));
    }

    #[test]
    fn coarse_pixels_fade_the_pattern() {
        let o = op(Params::defaults(PARAMS)); // spacing 120 m
        let r = Region::on_grid(128.0, 0, 0, 16, 16);
        let (hs, _) = sources(&o, r, false);
        let (f, g) = o.candidate(&hs, r, 128.0, &Cancel::default()).unwrap();
        let h = pick(&hs, &r, "height").unwrap();
        assert!(f.bits_eq(&h));
        // a faded pattern leaves its mean behind
        assert!(
            g.data()
                .iter()
                .all(|&v| (0.0..=o.mean_g + 1e-6).contains(&v))
        );
        assert!(g.data().iter().any(|&v| v > 0.5 * o.mean_g));
    }

    fn check_volume(keep: f64, bound: f64, mask: bool) {
        let o = op(Params::defaults(PARAMS)
            .with("keep_scale", ParamValue::Float(keep))
            .with("spacing", ParamValue::Float(40.0))
            .with("flow_scale", ParamValue::Float(30.0))
            .with("min_slope", ParamValue::Float(3.0)));
        let out = Region::on_grid(2.0, 0, 0, 640, 640);
        let (hs, ms) = sources_with(&o, out, mask, hill);
        let c = Cancel::default();
        let (res, _) = o.run(&hs, &ms, out, &c).unwrap();
        let h = pick(&hs, &out, "height").unwrap();
        let d = o.change(&hs, &ms, out, &c).unwrap();
        let md = volume::mean_abs(&d, out).unwrap();
        let dm = volume::mean_change(&h, &res, out).unwrap().abs();
        eprintln!("keep {keep} mask {mask}: mean change {dm:.3e}, mean |d| {md:.3e}");
        assert!(md > 0.05, "{md}");
        assert!(dm < bound * md, "keep {keep} mask {mask}: {dm} vs {md}");
    }

    #[test]
    fn volume_is_kept_exact_and_coarse_with_and_without_mask() {
        // keep 40 m at 2 m pixels: exact path; keep 120 m: coarse path (level 1).
        for (keep, bound) in [(40.0, 1e-4), (120.0, 1e-2)] {
            for mask in [false, true] {
                check_volume(keep, bound, mask);
            }
        }
    }

    #[test]
    fn tiles_agree_with_the_whole() {
        for keep in [30.0, 300.0] {
            let o = op(Params::defaults(PARAMS).with("keep_scale", ParamValue::Float(keep)));
            let out = Region::on_grid(2.0, -10, 3, 160, 120);
            let c = Cancel::default();
            let (hs, ms) = sources(&o, out, true);
            let (whole, gw) = o.run(&hs, &ms, out, &c).unwrap();
            let part = Region::on_grid(2.0, 37, 21, 50, 61);
            let (hs, ms) = sources(&o, part, true);
            let (tile, gt) = o.run(&hs, &ms, part, &c).unwrap();
            let cut = whole.crop(&part).unwrap();
            for (a, b) in cut.data().iter().zip(tile.data()) {
                assert!((a - b).abs() <= 1e-3, "keep {keep}: {a} {b}");
            }
            assert!(gw.crop(&part).unwrap().bits_eq(&gt));
        }
    }

    #[test]
    fn bad_params_are_errors() {
        let p = Params::defaults(PARAMS).with("spacing", ParamValue::Float(0.0));
        assert!(GullyOp::new(&p, 1).is_err());
        let p = Params::defaults(PARAMS).with("depth", ParamValue::Float(f64::NAN));
        assert!(GullyOp::new(&p, 1).is_err());
        let plan = GullyCarve.input_regions(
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
        let (hs, _) = sources(&o, r, false);
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
        assert!(matches!(
            o.candidate(&hs, r, 4.0, &Cancel(Some(flag))),
            Err(NodeError::Cancelled)
        ));
    }
}
