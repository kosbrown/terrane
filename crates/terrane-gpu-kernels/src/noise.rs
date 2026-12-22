//! GPU kernel of `basic.noise` (pack basic, plan 3.1 and 2.10). Owner GP3.
//!
//! The WGSL (`shaders/noise/noise.wgsl`) ports the CPU reference of the node
//! (`terrane_pack_basic::noise`, built from `terrane_core::noise` of E3) step by step:
//!
//! - **World positions** stay integers. A pixel's world index is two u32 words; its centre is
//!   `((2 i + 1) * px_q) >> 1` in Q32.32 (E3 step 2), the lattice position is the signed
//!   64 x 64 bit product `x_q * f_q` kept to its words 1..3 (step 5), the octave offset is added
//!   with carry (step 6), and only the 24-bit fraction becomes an f32 (step 7). The warp
//!   displacement enters as Q32.32 by step 8. The simplex skew runs on 128-bit words (simplex
//!   steps 1-6). No f64 and no f32 world coordinate appear anywhere.
//! - **Hashes** come from the shared WGSL hash (`gpu::wgsl::HASH`, checked against
//!   `ops::hash::TEST_VECTORS`); gradient directions are read from the `DIR2` table, which the
//!   host uploads as f32 bits (no sin or cos, no decimal literal to round).
//! - **The host** does what E3 calls host work: the frequency of every octave, the octave
//!   offsets, keys and amplitudes (`FbmPlan`), the grid in fixed point (`Grid::from_region`),
//!   and it sends them as words. The float part of each basis repeats the CPU's operations in
//!   the CPU's order.
//!
//! Every kind (fBm, ridged, billow, cellular), basis (gradient, value, simplex) and cell value
//! (nearest, second nearest, edge), with and without warp, with and without the octave fade
//! (HR7), runs on the GPU. The octave fade is host work: [`Settings::plan`] fades the plan for
//! the pixel size of the request (`FbmPlan::faded`), so the octave records carry the faded
//! amplitudes (f32 bits), the skipped octaves are not sent, and the mean of the faded part of
//! the terms goes to the shader as the header word `bias`. The results are not
//! bit-equal to the CPU (a GPU may fuse a multiply and an add, and `sqrt` is not exact), but
//! within [`GpuTol::SMOOTH`] (2e-5 of the world height range) of it.
//!
//! # What runs on the CPU instead ([`NoiseKernel::supports`] is false)
//!
//! - **The kinds and the cell value of HR12** ([`CPU_ONLY_KINDS`]: Damped ridged, Damped
//!   turbulence, Exponential; [`CPU_ONLY_CELL_VALUES`]: Exact edge). The kernel has no WGSL for
//!   them, so with Auto and with GPU preferred they run on the CPU (`CpuReason::Unsupported`),
//!   without an error or a notice. A port is possible: their sums use the same fixed-point
//!   lattice steps; the damped turbulence adds a per-octave displacement and the exact edge a
//!   second pass over the cells.
//! - **The kind Dendritic of HL8** (in [`CPU_ONLY_KINDS`]): a network of links built from
//!   per-cell caches; no port is planned.
//! - **The kinds Gabor, Phasor and Wavelet of HL22** (in [`CPU_ONLY_KINDS`]): sparse kernel
//!   sums and a coefficient tile; the plan keeps them on the CPU.
//! - **Strong warp on fine detail.** A warp moves the position by `warp x n`, where `n` is a
//!   noise in `-1..1` computed in f32. A difference of a few last bits of `n` moves the
//!   position by up to about `warp x 2^-20` metres, and the height then changes by that distance
//!   times its slope. When the estimate [`warp_error`] of this change exceeds
//!   [`WARP_ERROR_LIMIT`] (1e-5) of the amplitude, the node runs on the CPU. With the default
//!   settings (gradient fBm, period 4000 m, 8 octaves, roughness 0.5) this happens above a
//!   warp of about 7000 m (ridged: 3500 m, simplex: 2600 m, cellular: 21 km). The limit scales
//!   with the period and falls with more octaves, a higher roughness or lacunarity.
//! - Settings that the CPU itself refuses (an error is reported there).
//! - The node has no id output; the cellular id is never produced by this kernel (rule B1.1).
//!
//! # Speed (estimates)
//!
//! All figures here are **estimates**: lavapipe (software Vulkan, 2 LLVM threads) on a shared
//! 4-core machine without a hardware GPU, 1024 x 1024 px at 16 m, one run after the pipeline
//! was compiled, upload and readback included (`speed_table` in `tests/noise_parity.rs`).
//! The CPU column is the engine with 2 threads in the test build. They show the relative cost
//! of the settings only; no hardware GPU was measured.
//!
//! | Setting | lavapipe ns/px (estimate) | CPU ns/px, 2 threads (estimate) |
//! |---|---:|---:|
//! | defaults (gradient, 8 octaves) | about 70 | about 90 |
//! | value basis | about 60 | about 20 |
//! | simplex basis | about 95 | about 160 |
//! | 16 octaves | about 120 | about 220 |
//! | cellular | about 60 | about 20 |
//! | fBm with warp | about 135 | about 190 |
//! | 4096 px in 2048 tiles (ridged, warp) | about 140 | not measured |
//!
//! A hardware GPU is expected to be one to two orders of magnitude faster than lavapipe
//! (estimate; plan 2.10 expects 5-20x over the CPU, also an estimate). The static cost rule
//! sends jobs of at least 512 x 512 px (`MIN_PX_SOURCE`) to the GPU until GP2's calibration
//! measures the real costs.

use crate::invalid;
use terrane_core::ctx::{EvalCtx, LevelInfo, Quality};
use terrane_core::error::NodeError;
use terrane_core::field::{FieldKind, Unit};
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    GpuBind, GpuCaps, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuOutput, GpuTol, MIN_PX_SOURCE,
    TolScale,
};
use terrane_core::gpu::wgsl;
use terrane_core::noise::cellular;
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, FbmPlan};
use terrane_core::noise::gradient::{self, DIR2};
use terrane_core::noise::simplex;
use terrane_core::noise::value::{Grid, NoiseKey};
use terrane_core::noise::warp::Warp;
use terrane_core::ops::hash::{combine_seeds, u64_words};
use terrane_core::params::Params;
use terrane_core::region::Region;

/// The WGSL of the kernel (joined after `COMMON`, `CELL`, `HASH`).
pub const NOISE_WGSL: &str = include_str!("../shaders/noise/noise.wgsl");
/// The entry point.
pub const ENTRY: &str = "main";
/// The program id (names the cached pipeline).
pub const PROGRAM_ID: &str = "basic.noise";

/// Salt of the noise key (`terrane_pack_basic::noise::SALT`; a test compares them).
pub const SALT: u32 = 0xB0A5_1C01;
/// Salt of the warp noises (`terrane_pack_basic::noise::WARP_SALT`).
pub const WARP_SALT: u32 = 0xB0A5_1C02;
/// Octaves of the warp noise (`terrane_pack_basic::noise::WARP_OCTAVES`).
pub const WARP_OCTAVES: u32 = 4;
/// Most octaves of the sum (`terrane_pack_basic::noise::MAX_OCTAVES`).
pub const MAX_OCTAVES: i64 = 16;
/// Scale of F2 for the `second` cellular value (`terrane_pack_basic::noise::CELL_F2_SCALE`).
pub const CELL_F2_SCALE: f32 = 0.625;

/// Kinds of the node that the kernel declines (HR12, HL8 and HL22: CPU only).
pub const CPU_ONLY_KINDS: &[&str] = &[
    "damped_ridged",
    "damped_turbulence",
    "exponential",
    "dendritic",
    "gabor",
    "phasor",
    "wavelet",
];
/// Cell values of the cellular kind that the kernel declines (HR12: CPU only).
pub const CPU_ONLY_CELL_VALUES: &[&str] = &["exact_edge"];

/// True when the parameters choose a kind or cell value without a GPU port.
pub fn is_cpu_only(p: &Params) -> bool {
    let kind = p.choice("kind").unwrap_or("");
    CPU_ONLY_KINDS.contains(&kind)
        || (kind == "cellular"
            && CPU_ONLY_CELL_VALUES.contains(&p.choice("cell_value").unwrap_or("")))
}

/// Words of the uniform header (`NoiseHeader` in the WGSL).
pub const HEADER_WORDS: usize = 28;
/// Words of the DIR2 table at the start of the table buffer.
pub const DIR_WORDS: usize = 32;
/// Words of one octave record.
pub const RECORD_WORDS: usize = 16;

/// The largest estimated warp error, as a fraction of the amplitude, that the kernel accepts.
/// Measured errors stay below a third of the estimate (test `warp_error_calibration`), so the
/// error stays below 2e-5 of the world height range while the amplitude is at most about six
/// times that range.
pub const WARP_ERROR_LIMIT: f32 = 1e-5;
/// Position error of the warp per metre of warp: 2^-20 (8 last bits of a value near 1; the
/// warp sums 4 octaves).
pub const WARP_POS_ERR: f32 = 1.0 / 1_048_576.0;

/// Bound of the derivative of one octave per lattice unit, by basis (value and gradient stay
/// below about 3, simplex has steeper kernels).
fn basis_slope(b: Basis) -> f32 {
    match b {
        Basis::Value | Basis::Gradient => 3.0,
        Basis::Simplex => 8.0,
    }
}

static HEIGHT_OUT: &[GpuOutput] = &[GpuOutput {
    id: "height",
    scale: TolScale::HeightRange,
    tol: GpuTol::SMOOTH,
}];

/// The kernel spec of `basic.noise`: impl_version 1 of the node, kernel version 2 (HR7: the
/// octave fade, the header word `bias`).
pub static NOISE_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: HEIGHT_OUT,
    min_px: MIN_PX_SOURCE,
    ..GpuKernelSpec::new("basic.noise", 1, KERNEL_VERSION)
};

/// The version of this kernel: 2 since the octave fade (HR7).
pub const KERNEL_VERSION: u32 = 2;

/// The noise kind (option ids of the node's `kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fbm = 0,
    Ridged = 1,
    Billow = 2,
    Cellular = 3,
}

/// The value of a cellular cell (option ids of the node's `cell_value`; header word
/// [`H_CELL_VALUE`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellValue {
    /// Distance to the nearest feature point.
    Nearest = 0,
    /// Distance to the second nearest feature point.
    Second = 1,
    /// Distance to the edge between the two nearest cells.
    Edge = 2,
    /// The exact edge distance: CPU only, never sent to the GPU.
    ExactEdge = 3,
}

/// The settings the kernel reads from the node's parameters, the same way the node reads them
/// (`terrane_pack_basic::noise::NoiseSettings::from_params`; the tests compare both).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub kind: Kind,
    pub fbm: Fbm,
    pub cell_value: CellValue,
    pub jitter: f32,
    pub warp: Option<Warp>,
    pub amplitude: f32,
    pub base: f32,
    /// The octave fade (HR7): fade the octaves shorter than 2 pixels of the request.
    pub octave_fade: bool,
}

fn bad(id: &str, v: &str) -> NodeError {
    NodeError::bad_param(id, format!("unknown option `{v}`"))
}

/// Lacunarity of the warp fBm: the same value as `warp_fbm` of `terrane_pack_basic::noise`.
const WARP_LACUNARITY: f32 = 2.0;
/// Roughness (gain per octave) of the warp fBm: the same value as `warp_fbm` of
/// `terrane_pack_basic::noise`.
const WARP_ROUGHNESS: f32 = 0.5;

fn parse_kind(p: &Params) -> Result<Kind, NodeError> {
    Ok(match p.choice("kind")? {
        "fbm" => Kind::Fbm,
        "ridged" => Kind::Ridged,
        "billow" => Kind::Billow,
        "cellular" => Kind::Cellular,
        k => return Err(bad("kind", k)),
    })
}

fn parse_basis(p: &Params) -> Result<Basis, NodeError> {
    Ok(match p.choice("basis")? {
        "gradient" => Basis::Gradient,
        "value" => Basis::Value,
        "simplex" => Basis::Simplex,
        b => return Err(bad("basis", b)),
    })
}

fn parse_cell_value(p: &Params) -> Result<CellValue, NodeError> {
    Ok(match p.choice("cell_value")? {
        "nearest" => CellValue::Nearest,
        "second" => CellValue::Second,
        "edge" => CellValue::Edge,
        // CPU only: `supports` declines it for the cellular kind before the WGSL could
        // see it; other kinds ignore the cell value
        "exact_edge" => CellValue::ExactEdge,
        c => return Err(bad("cell_value", c)),
    })
}

/// The domain warp of `warp_m` metres (`None` when it is off), as the node builds it.
fn warp_settings(key: NoiseKey, period: f32, warp_m: f32) -> Result<Option<Warp>, NodeError> {
    if warp_m <= 0.0 {
        return Ok(None);
    }
    let wf = Fbm::new(
        key.with_salt(WARP_SALT),
        Basis::Gradient,
        FbmMode::Standard,
        period,
        WARP_OCTAVES,
        WARP_LACUNARITY,
        WARP_ROUGHNESS,
    )?;
    Ok(Some(Warp::new(&wf, warp_m, 1)?))
}

impl Settings {
    /// Reads the settings; `node_seed` is `ctx.seed()`.
    pub fn from_params(p: &Params, node_seed: u64) -> Result<Self, NodeError> {
        let kind = parse_kind(p)?;
        let mode = match kind {
            Kind::Ridged => FbmMode::Ridged,
            Kind::Billow => FbmMode::Billow,
            _ => FbmMode::Standard,
        };
        let basis = parse_basis(p)?;
        let key = NoiseKey::new(combine_seeds(node_seed, p.seed("seed")?), SALT);
        let period = p.float32("period")?;
        let octaves = p.int("octaves")?.clamp(1, MAX_OCTAVES) as u32;
        let fbm = Fbm::new(
            key,
            basis,
            mode,
            period,
            octaves,
            p.float32("lacunarity")?,
            p.float32("roughness")?,
        )?;
        let cell_value = parse_cell_value(p)?;
        let warp = warp_settings(key, period, p.float32("warp")?)?;
        let amplitude = p.float32("amplitude")?;
        let base = p.float32("base")?;
        if !(amplitude.is_finite() && base.is_finite()) {
            return Err(NodeError::bad_param("amplitude", "must be finite"));
        }
        let jitter = p.float32("jitter")?;
        Ok(Self {
            kind,
            fbm,
            cell_value,
            // as `cellular::cellular2` uses it: clamped, 1 when not finite
            jitter: if jitter.is_finite() {
                jitter.clamp(0.0, 1.0)
            } else {
                1.0
            },
            warp,
            amplitude,
            base,
            octave_fade: p.bool("octave_fade")?,
        })
    }

    /// The plan of the sum for pixels of `px_q` metres (Q32.32): faded when `octave_fade` is on
    /// and the kind is a sum (`terrane_pack_basic::noise::NoiseSettings::plan`).
    pub fn plan(&self, px_q: u64) -> Result<FbmPlan, NodeError> {
        let plan = self.fbm.plan()?;
        Ok(if self.octave_fade && self.kind != Kind::Cellular {
            plan.faded(px_q)
        } else {
            plan
        })
    }
}

/// Estimated height error of the warp as a fraction of the amplitude: the position error
/// `warp x 2^-20` times the largest slope of the unit noise `u` per metre. The slope of an fBm
/// is at most `norm x sum_k amp_k x f_k x s` with `s` 3 for value and gradient and 8 for
/// simplex noise (ridged: twice that), and `u = n / 2 + 1 / 2`; the
/// slope of cellular noise is at most `2 f` (`f1` and `f2` change by at most one lattice unit
/// per unit, the edge value by two).
pub fn warp_error(s: &Settings, plan: &FbmPlan) -> f32 {
    let Some(w) = &s.warp else {
        return 0.0;
    };
    let slope = match s.kind {
        Kind::Cellular => 2.0 * s.fbm.freq.to_f32(),
        _ => {
            let sum: f32 = plan.octaves.iter().map(|o| o.amp * o.freq.to_f32()).sum();
            let ridge = if s.kind == Kind::Ridged { 2.0 } else { 1.0 };
            0.5 * plan.norm * sum * basis_slope(s.fbm.basis) * ridge
        }
    };
    w.amp_m.abs() * WARP_POS_ERR * slope
}

// Word offsets of the uniform header: the `H_*` constants of `NoiseHeader` in the WGSL.
/// First of the two words of the first sample's x index (i64).
const H_IX0: usize = 0;
/// First of the two words of the first sample's y index (i64).
const H_IY0: usize = 2;
/// First of the two words of the pixel size (Q32.32 metres).
const H_PXQ: usize = 4;
const H_KIND: usize = 6;
const H_BASIS: usize = 7;
const H_OCTAVES: usize = 8;
const H_NORM: usize = 9;
const H_AMPLITUDE: usize = 10;
const H_BASE: usize = 11;
const H_JITTER: usize = 12;
const H_CELL_VALUE: usize = 13;
/// 1 when the warp is on.
const H_WARP: usize = 14;
const H_WARP_AMP: usize = 15;
const H_WARP_OCTAVES: usize = 16;
const H_WARP_NORM_X: usize = 17;
const H_WARP_NORM_Y: usize = 18;
const H_G2: usize = 19;
const H_SIMPLEX_SCALE: usize = 20;
const H_GRADIENT_SCALE: usize = 21;
const H_CELL_F2_SCALE: usize = 22;
const H_SALT_Y: usize = 23;
const H_BIAS: usize = 24;

/// The uniform header (28 words; the layout of `NoiseHeader` in the WGSL; words 25..28 unused).
pub fn header(s: &Settings, plan: &FbmPlan, grid: &Grid) -> [u32; HEADER_WORDS] {
    let mut h = [0u32; HEADER_WORDS];
    h[H_IX0..H_IX0 + 2].copy_from_slice(&u64_words(grid.ix0 as u64));
    h[H_IY0..H_IY0 + 2].copy_from_slice(&u64_words(grid.iy0 as u64));
    h[H_PXQ..H_PXQ + 2].copy_from_slice(&u64_words(grid.px_q));
    h[H_KIND] = s.kind as u32;
    h[H_BASIS] = match s.fbm.basis {
        Basis::Value => 0,
        Basis::Gradient => 1,
        Basis::Simplex => 2,
    };
    h[H_OCTAVES] = plan.octaves.len() as u32;
    h[H_NORM] = plan.norm.to_bits();
    h[H_AMPLITUDE] = s.amplitude.to_bits();
    h[H_BASE] = s.base.to_bits();
    h[H_JITTER] = s.jitter.to_bits();
    h[H_CELL_VALUE] = s.cell_value as u32;
    if let Some(w) = &s.warp {
        h[H_WARP] = 1;
        h[H_WARP_AMP] = w.amp_m.to_bits();
        h[H_WARP_OCTAVES] = w.x.octaves.len() as u32;
        h[H_WARP_NORM_X] = w.x.norm.to_bits();
        h[H_WARP_NORM_Y] = w.y.norm.to_bits();
    }
    h[H_G2] = simplex::G2.to_bits();
    h[H_SIMPLEX_SCALE] = simplex::SCALE2.to_bits();
    h[H_GRADIENT_SCALE] = gradient::SCALE2.to_bits();
    h[H_CELL_F2_SCALE] = CELL_F2_SCALE.to_bits();
    h[H_SALT_Y] = cellular::SALT_Y;
    h[H_BIAS] = plan.bias.to_bits();
    h
}

fn push_plan(t: &mut Vec<u32>, plan: &FbmPlan) {
    for o in &plan.octaves {
        let [f0, f1] = u64_words(o.freq.0);
        let [cx0, cx1] = u64_words(o.off.cell[0] as u64);
        let [cy0, cy1] = u64_words(o.off.cell[1] as u64);
        let [s0, s1] = u64_words(o.key.seed);
        t.extend_from_slice(&[
            f0,
            f1,
            cx0,
            cx1,
            cy0,
            cy1,
            o.off.frac[0],
            o.off.frac[1],
            s0,
            s1,
            o.key.salt,
            o.key.round,
            o.amp.to_bits(),
            0,
            0,
            0,
        ]);
    }
}

/// The table buffer: DIR2 as f32 bits, then the octave records of the sum, of the warp x noise
/// and of the warp y noise.
pub fn table(s: &Settings, plan: &FbmPlan) -> Vec<u32> {
    let warp_n = s.warp.as_ref().map_or(0, |w| w.x.octaves.len() * 2);
    let mut t = Vec::with_capacity(DIR_WORDS + (plan.octaves.len() + warp_n) * RECORD_WORDS);
    for d in DIR2 {
        t.push(d[0].to_bits());
        t.push(d[1].to_bits());
    }
    push_plan(&mut t, plan);
    if let Some(w) = &s.warp {
        push_plan(&mut t, &w.x);
        push_plan(&mut t, &w.y);
    }
    t
}

fn header_bytes(h: &[u32; HEADER_WORDS]) -> Vec<u8> {
    h.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The noise on `r` on the GPU: one dispatch over the region, then the readback.
pub fn render(
    gx: &mut dyn GpuCtx,
    r: Region,
    s: &Settings,
) -> Result<terrane_core::field::Field, GpuError> {
    let grid = Grid::from_region(&r).map_err(invalid)?;
    let plan = s.plan(grid.px_q).map_err(invalid)?;
    let tab = gx.upload_raw(&table(s, &plan))?;
    let out = gx.alloc(r.w, r.h, 1)?;
    let prog = gx.program(
        PROGRAM_ID,
        &[wgsl::COMMON, wgsl::CELL, wgsl::HASH, NOISE_WGSL],
        ENTRY,
    )?;
    gx.dispatch_rows(
        prog,
        &[GpuBind::read(tab), GpuBind::read_write(out)],
        &header_bytes(&header(s, &plan, &grid)),
        [r.w, r.h],
    )?;
    Ok(gx
        .readback(out, FieldKind::Height, r)?
        .with_unit(Unit::Metres))
}

/// The GPU kernel of `basic.noise` (Pointwise source).
pub struct NoiseKernel;

impl GpuKernel for NoiseKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        &NOISE_KSPEC
    }

    /// False for the CPU-only kinds, for settings the CPU refuses and for strong warps on fine
    /// detail (module docs).
    fn supports(&self, p: &Params, _q: Quality, _l: LevelInfo, _c: &GpuCaps) -> bool {
        if is_cpu_only(p) {
            return false;
        }
        let Ok(s) = Settings::from_params(p, 0) else {
            return false;
        };
        let Ok(plan) = s.fbm.plan() else {
            return false;
        };
        warp_error(&s, &plan) <= WARP_ERROR_LIMIT
    }

    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let s = Settings::from_params(ctx.p(), ctx.seed()).map_err(invalid)?;
        let f = render(gx, ctx.region(), &s)?;
        ctx.set("height", f);
        Ok(())
    }
}

/// The one instance of [`NoiseKernel`].
pub static NOISE_KERNEL: NoiseKernel = NoiseKernel;

/// Attaches the kernel of `basic.noise`.
pub(crate) fn attach(reg: &mut GpuRegistry) {
    reg.attach(&NOISE_KERNEL);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::params::{ParamValue, Params};

    #[test]
    fn spec_is_valid() {
        assert!(NOISE_KSPEC.problems().is_empty());
        assert_eq!(NOISE_KERNEL.spec().type_id, "basic.noise");
        assert!(NOISE_KSPEC.produces("height"));
    }

    #[test]
    fn wgsl_has_no_float_world_coordinate_or_trigonometry() {
        let code: String = NOISE_WGSL
            .lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        for bad in ["sin(", "cos(", "f64", "exp(", "pow(", "tan("] {
            assert!(!code.contains(bad), "{bad}");
        }
        // the header size of the WGSL struct
        assert!(NOISE_WGSL.contains("array<vec4<u32>, 7>"));
        assert_eq!(HEADER_WORDS, 7 * 4);
    }

    fn params(kind: &str, warp: f64) -> Params {
        Params::defaults(terrane_pack_basic::noise::SPEC.params)
            .with("kind", ParamValue::Enum(kind.into()))
            .with("warp", ParamValue::Float(warp))
    }

    #[test]
    fn constants_equal_the_node() {
        use terrane_pack_basic::noise as n;
        assert_eq!(SALT, n::SALT);
        assert_eq!(WARP_SALT, n::WARP_SALT);
        assert_eq!(WARP_OCTAVES, n::WARP_OCTAVES);
        assert_eq!(MAX_OCTAVES, n::MAX_OCTAVES);
        assert_eq!(CELL_F2_SCALE.to_bits(), n::CELL_F2_SCALE.to_bits());
        assert_eq!(NOISE_KSPEC.for_impl_version, n::SPEC.impl_version);
    }

    #[test]
    fn settings_equal_the_node_settings() {
        use terrane_pack_basic::noise::NoiseSettings;
        for kind in ["fbm", "ridged", "billow", "cellular"] {
            for warp in [0.0, 700.0] {
                let p = params(kind, warp).with("jitter", ParamValue::Float(0.25));
                let a = Settings::from_params(&p, 77).unwrap();
                let b = NoiseSettings::from_params(&p, 77).unwrap();
                assert_eq!(a.fbm, b.fbm);
                assert_eq!(a.warp, b.warp);
                assert_eq!(a.jitter, b.jitter);
                assert_eq!(a.amplitude, b.amplitude);
                assert_eq!(a.base, b.base);
                assert_eq!(a.kind as u32, b.kind as u32);
                assert_eq!(a.octave_fade, b.octave_fade);
                // the same faded plan for every pixel size
                for fade in [false, true] {
                    let mut a = a.clone();
                    let mut b = b.clone();
                    a.octave_fade = fade;
                    b.octave_fade = fade;
                    for px_q in [1u64 << 32, 16 << 32, 64 << 32, 1000 << 32] {
                        assert_eq!(a.plan(px_q).unwrap(), b.plan(px_q).unwrap());
                    }
                }
            }
        }
        let bad = params("x", 0.0);
        assert!(Settings::from_params(&bad, 0).is_err());
        assert!(!NOISE_KERNEL.supports(&bad, Quality::Preview, LevelInfo::FINAL, &caps()));
    }

    #[test]
    fn declines_the_cpu_only_kinds_and_cell_values() {
        let c = caps();
        let (q, l) = (Quality::Final, LevelInfo::FINAL);
        // every option of the node is either ported or declined
        let options = |id: &str| match terrane_pack_basic::noise::SPEC
            .params
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.kind)
        {
            Some(terrane_core::params::ParamKind::Enum { options, .. }) => options,
            _ => &[],
        };
        for (kind, _) in options("kind") {
            let p = params(kind, 0.0);
            let declined = CPU_ONLY_KINDS.contains(kind);
            assert_eq!(NOISE_KERNEL.supports(&p, q, l, &c), !declined, "{kind}");
            assert_eq!(is_cpu_only(&p), declined, "{kind}");
        }
        for (cv, _) in options("cell_value") {
            let p = params("cellular", 0.0).with("cell_value", ParamValue::Enum((*cv).into()));
            let declined = CPU_ONLY_CELL_VALUES.contains(cv);
            assert_eq!(NOISE_KERNEL.supports(&p, q, l, &c), !declined, "{cv}");
            // the cell value only matters for the cellular kind
            let fbm = params("fbm", 0.0).with("cell_value", ParamValue::Enum((*cv).into()));
            assert!(NOISE_KERNEL.supports(&fbm, q, l, &c), "{cv}");
        }
        assert_eq!(options("kind").len(), 11);
        assert_eq!(options("cell_value").len(), 4);
    }

    #[test]
    fn cpu_only_lists_match_the_node() {
        use terrane_core::params::{ParamValue, Params};
        use terrane_pack_basic::noise::{NoiseSettings, SPEC};
        for kind in CPU_ONLY_KINDS {
            let p = Params::defaults(SPEC.params).with("kind", ParamValue::Enum((*kind).into()));
            assert!(
                NoiseSettings::from_params(&p, 0).unwrap().is_cpu_only(),
                "{kind}"
            );
        }
        for cv in CPU_ONLY_CELL_VALUES {
            let p = Params::defaults(SPEC.params)
                .with("kind", ParamValue::Enum("cellular".into()))
                .with("cell_value", ParamValue::Enum((*cv).into()));
            assert!(
                NoiseSettings::from_params(&p, 0).unwrap().is_cpu_only(),
                "{cv}"
            );
        }
    }

    /// The new kinds through the engine on the test device (lavapipe here) with Auto and with
    /// GPU preferred, both strict: no error, CPU-tagged, no GPU job, the CPU's bits. Skipped
    /// without a device. A 512 x 512 request so that Auto's cost rule would choose the GPU.
    #[test]
    fn auto_and_gpu_preferred_run_the_cpu_only_kinds_on_the_cpu() {
        use std::sync::Arc;
        use terrane_core::eval::backend::BackendTag;
        use terrane_core::eval::budget::Budget;
        use terrane_core::eval::engine::Engine;
        use terrane_core::eval::exec::ParallelExecutor;
        use terrane_core::eval::request::{CancelToken, DEFAULT_CONTEXT_RES, EvalOpts};
        use terrane_core::gpu::cost::StaticCost;
        use terrane_core::gpu::types::{ComputePolicy, GpuSetup, SelfTest};
        use terrane_core::graph::{GraphDoc, GraphSnapshot, NodeDoc, PortRef};
        use terrane_core::registry::Registry;
        use terrane_core::world::WorldInfo;
        use terrane_testkit_gpu::faulty::FaultyExecutor;
        use terrane_testkit_gpu::runner;

        let _serial = runner::serial();
        let Some(device) = runner::device() else {
            println!("skipped: no GPU device");
            return;
        };
        let mut reg = Registry::new();
        terrane_pack_basic::register(&mut reg);
        let reg = Arc::new(reg);
        // a fresh engine per run, so that no result comes from a cache
        let engine =
            || ParallelExecutor::new(Arc::new(Engine::new(reg.clone(), Budget::new(1 << 30))));
        let base = EvalOpts {
            world: WorldInfo::default(),
            threads: runner::eval_threads(),
            ..EvalOpts::build(DEFAULT_CONTEXT_RES)
        };
        let r = Region::on_grid(16.0, -40, 25, 512, 512);
        let mut cases: Vec<Params> = CPU_ONLY_KINDS.iter().map(|k| params(k, 0.0)).collect();
        cases.push(
            params("cellular", 0.0).with("cell_value", ParamValue::Enum("exact_edge".into())),
        );
        for p in cases {
            let mut g = GraphDoc::new();
            let mut d = NodeDoc::new("basic.noise");
            d.params = p.clone();
            let id = g.add_node(d);
            let g = GraphSnapshot::new(g, 0);
            let port = PortRef::new(id, "height");
            let cpu = engine().evaluate(&g, &port, r, &base, &CancelToken::new());
            let cpu = cpu.result.unwrap();
            for policy in [ComputePolicy::Auto, ComputePolicy::GpuPreferred] {
                let mut k = GpuRegistry::for_nodes(&reg);
                k.attach(&NOISE_KERNEL);
                let fx =
                    Arc::new(FaultyExecutor::new(device.clone()).with_selftest(SelfTest::Passed));
                let setup = GpuSetup::new(fx.clone(), Arc::new(k), policy, Arc::new(StaticCost))
                    .with_strict(true);
                let o = EvalOpts {
                    compute: Some(setup),
                    ..base.clone()
                };
                let out = engine().evaluate(&g, &port, r, &o, &CancelToken::new());
                let tags = out.exec.backends.get(&id).cloned().unwrap_or_default();
                assert!(
                    !tags.is_empty() && tags.iter().all(|t| *t == BackendTag::Cpu),
                    "{policy:?} {p:?}: {tags:?}"
                );
                assert!(out.report.gpu_notices.is_empty());
                assert!(fx.records().is_empty(), "{policy:?}: a GPU job ran");
                let f = out.result.unwrap();
                let (a, b) = (f.as_field().unwrap(), cpu.as_field().unwrap());
                assert!(a.bits_eq(b), "{policy:?} {p:?}");
            }
        }
    }

    fn caps() -> GpuCaps {
        GpuCaps::portable("test", terrane_core::gpu::types::AdapterKind::Software)
    }

    #[test]
    fn table_and_header_layout() {
        let p = params("ridged", 500.0).with("octaves", ParamValue::Int(5));
        let s = Settings::from_params(&p, 3).unwrap();
        let plan = s.fbm.plan().unwrap();
        let t = table(&s, &plan);
        assert_eq!(
            t.len(),
            DIR_WORDS + (5 + 2 * WARP_OCTAVES as usize) * RECORD_WORDS
        );
        assert_eq!(f32::from_bits(t[2]), DIR2[1][0]);
        let o = &plan.octaves[2];
        let r = DIR_WORDS + 2 * RECORD_WORDS;
        assert_eq!(u64::from(t[r]) | u64::from(t[r + 1]) << 32, o.freq.0);
        assert_eq!(t[r + 11], o.key.round);
        assert_eq!(f32::from_bits(t[r + 12]), o.amp);
        let r = Region::on_grid(8.0, -5, 7, 10, 10);
        let g = Grid::from_region(&r).unwrap();
        let h = header(&s, &plan, &g);
        assert_eq!((u64::from(h[0]) | u64::from(h[1]) << 32) as i64, -5);
        assert_eq!(u64::from(h[4]) | u64::from(h[5]) << 32, g.px_q);
        assert_eq!(h[6], 1);
        assert_eq!(h[8], 5);
        assert_eq!(h[14], 1);
        assert_eq!(h[16], WARP_OCTAVES);
        assert_eq!(h[24], 0);
        assert_eq!(header_bytes(&h).len(), HEADER_WORDS * 4);
    }

    #[test]
    fn octave_fade_sends_the_faded_plan() {
        // 8 octaves of 4000 m on 64 m pixels: periods 62.5 ... 0.49 pixels, the octaves of
        // 0.98 pixels and less are skipped, the one of 1.95 pixels is faded a little
        let p = params("ridged", 0.0).with("octave_fade", ParamValue::Bool(true));
        let s = Settings::from_params(&p, 3).unwrap();
        let r = Region::on_grid(64.0, 0, 0, 8, 8);
        let g = Grid::from_region(&r).unwrap();
        let plan = s.plan(g.px_q).unwrap();
        let full = s.fbm.plan().unwrap();
        assert_eq!(plan.octaves.len(), 6);
        assert!(plan.octaves[5].amp < full.octaves[5].amp);
        assert_eq!(plan.octaves[4].amp, full.octaves[4].amp);
        assert_ne!(plan.bias, 0.0);
        let h = header(&s, &plan, &g);
        assert_eq!(h[8], 6);
        assert_eq!(f32::from_bits(h[24]), plan.bias);
        let t = table(&s, &plan);
        assert_eq!(t.len(), DIR_WORDS + 6 * RECORD_WORDS);
        assert_eq!(
            f32::from_bits(t[DIR_WORDS + 5 * RECORD_WORDS + 12]),
            plan.octaves[5].amp
        );
        // cellular ignores it
        let c = Settings::from_params(
            &params("cellular", 0.0).with("octave_fade", ParamValue::Bool(true)),
            3,
        )
        .unwrap();
        assert_eq!(c.plan(g.px_q).unwrap(), c.fbm.plan().unwrap());
        // the kernel spec carries the new kernel version
        assert_eq!(NOISE_KSPEC.kernel_version, 2);
    }

    #[test]
    fn strong_warp_on_fine_detail_runs_on_the_cpu() {
        let (q, l, c) = (Quality::Preview, LevelInfo::FINAL, caps());
        for kind in ["fbm", "ridged", "billow", "cellular"] {
            assert!(
                NOISE_KERNEL.supports(&params(kind, 0.0), q, l, &c),
                "{kind}"
            );
            assert!(
                NOISE_KERNEL.supports(&params(kind, 1500.0), q, l, &c),
                "{kind}"
            );
            let fine = params(kind, 100_000.0).with("period", ParamValue::Float(50.0));
            assert!(!NOISE_KERNEL.supports(&fine, q, l, &c), "{kind}");
        }
        // the error estimate grows with the warp
        let s = |w| Settings::from_params(&params("fbm", w), 0).unwrap();
        let e = |w| {
            let st = s(w);
            warp_error(&st, &st.fbm.plan().unwrap())
        };
        assert_eq!(e(0.0), 0.0);
        assert!(e(2000.0) > e(1000.0));
    }

    #[test]
    fn documented_warp_limits_of_the_defaults() {
        // the largest warp the kernel takes for the default settings (module docs)
        let limit = |kind: &str, basis: &str| {
            let p = params(kind, 1.0).with("basis", ParamValue::Enum(basis.into()));
            let s = Settings::from_params(&p, 0).unwrap();
            WARP_ERROR_LIMIT / warp_error(&s, &s.fbm.plan().unwrap())
        };
        let near = |v: f32, want: f32| (v / want - 1.0).abs() < 0.05;
        assert!(
            near(limit("fbm", "gradient"), 7000.0),
            "{}",
            limit("fbm", "gradient")
        );
        assert!(
            near(limit("ridged", "gradient"), 3500.0),
            "{}",
            limit("ridged", "gradient")
        );
        assert!(
            near(limit("fbm", "simplex"), 2600.0),
            "{}",
            limit("fbm", "simplex")
        );
        assert!(
            near(limit("cellular", "gradient"), 21_000.0),
            "{}",
            limit("cellular", "gradient")
        );
    }
}
