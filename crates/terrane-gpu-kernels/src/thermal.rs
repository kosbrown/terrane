//! GPU kernel of `erosion.thermal_erosion`, tile phase only (pack erosion N11, plan 3.11 and
//! 2.10). Owner GP4b.
//!
//! `prepare` (all `iterations` at the simulation resolution S) always runs on the CPU (the
//! structure rule of plan 2.10). The kernel computes the **tile phase**: on a final level finer
//! than S it adds the change of the `prepare` state to the node's own input and runs
//! `talus_detail` steps in a local pyramid at 1/4, 1/2 and full resolution (`align_px` 4),
//! carrying the change of a coarse level bilinearly to the next one. This is the CPU's tile
//! phase (`terrane_pack_erosion::thermal`) step for step:
//!
//! - **Same set-up.** Down-sampling, sampling of the state on the world lattice and the carry
//!   between levels run on the host with the same `terrane_core` operations as the node, in
//!   the evaluation pool (`GpuCtx::cpu`). The state comes from the node's `prepare` result by
//!   name ([`SimState::field`](terrane_core::node::SimState::field): `delta`, `debris`, `wear`,
//!   `soil`).
//! - **Same integers.** The GPU runs the two-layer kernel (`shaders/thermal.wgsl`) on whole
//!   numbers of quanta (65536 per metre) like the CPU, on 32-bit words relative to an offset
//!   per window: bedrock and debris layers, Jacobi over the 8 neighbours with ping-pong
//!   buffers, Talus and Collapse modes, anisotropy, the area and the removal masks, the
//!   no-bedrock option. The flux of an edge is computed by both cells from the same integers
//!   with multiplications only, so the GPU keeps the mass exactly too (outside removal areas).
//!   The products are f32 where the CPU uses f64: a flux can differ by one quantum (15 um) from
//!   the CPU's, which is why the result is within a tolerance and not bit-equal.
//! - **Batches.** The steps of a level go to the GPU in batches of [`BATCH`] with a checkpoint
//!   (cancel check, watchdog) after each batch; every pass is also cut into row strips.
//!
//! # When the kernel does no GPU work
//!
//! - **Rungs at or below S do not use the kernel.** At the pixel size of S or coarser the node's
//!   result is `input + change`, sampled on the world lattice, with no detail steps: there is
//!   nothing for the GPU to do. Refine levels that are not the final level of a request are the
//!   same cheap sum: [`ThermalKernel::supports`] is false for them (they run on the CPU). A
//!   final rung at or below S that is planned on the GPU (the planner cannot see S) is computed
//!   by the kernel on the host, bit-equal to the CPU, without GPU work. The kernel only helps
//!   in builds and preview rungs finer than S.
//! - `talus_detail = 0` (no detail steps): `supports` is false and the node runs on the CPU.
//! - Settings the CPU refuses (missing or invalid params): `supports` is false.
//! - Every output is produced: `height`, `debris`, `wear`, `soil_flow` and `masks` (the
//!   input masks passed through, plus `debris` and `debris_depth`, made on the host like the
//!   CPU). The engine always asks a node for all its outputs, so a kernel that left one out
//!   would never run.
//! - A window whose heights span more than [`MAX_SPAN_Q`] quanta (16384 m) does not fit 32-bit
//!   words: the kernel returns `Unsupported` and the node falls back to the CPU with a notice.
//!
//! # Tolerance (plan 2.10, confirmed on lavapipe)
//!
//! Heights and debris: 1e-3 of the world height range at most, RMS 1e-4, outlier fraction 1e-4
//! (Collapse mode: one quantum can decide whether a cliff collapses); masks the same in units
//! of one. Mass: exact in quanta inside the GPU kernel without a removal mask; the node's
//! output sum differs from the CPU's by far less than 1e-5 relative (measured in
//! `tests/thermal_parity.rs`).
//!
//! # Speed (estimates)
//!
//! All figures are **estimates** measured on lavapipe (software Vulkan, 2 LLVM threads) on a
//! shared 4-core machine without a hardware GPU (`speed_table` in `tests/thermal_parity.rs`):
//! a 1024 x 1024 px request at 4 m, 16x finer than S (three pyramid levels), `prepare` already
//! cached; the time includes the fixture input and the host set-up of every level. The CPU
//! column is the node's tile phase in a 2-thread evaluation pool. lavapipe runs the shader on
//! the same CPU cores; these numbers say nothing about GPU speed. Plan 2.10 expects 3-10x over
//! the CPU for the tile phase on a discrete GPU (also an estimate, not measured).
//!
//! | Detail steps | lavapipe ns/px (estimate) | CPU ns/px, 2 threads (estimate) |
//! |---|---:|---:|
//! | 4 | about 800 | about 800 |
//! | 16 | about 2900 | about 3100 |
//!
//! The static cost rule sends jobs of at least 1024 x 1024 px (`MIN_PX_FILTER`) to the GPU
//! until GP2's calibration measures the real costs.

use crate::invalid;
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, LevelInfo, Quality};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    GpuBind, GpuBuf, GpuCaps, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuOutput, GpuTol,
    MIN_PX_FILTER, TolScale,
};
use terrane_core::gpu::wgsl;
use terrane_core::maskset::MaskSet;
use terrane_core::ops::fmath;
use terrane_core::ops::pyramid::downsample;
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::params::Params;
use terrane_core::region::Region;

/// The WGSL of the kernel (joined after `COMMON`).
pub const THERMAL_WGSL: &str = include_str!("../shaders/thermal.wgsl");
/// Entry of the weathering pass.
pub const ENTRY_WEATHER: &str = "weather";
/// Entry of the flux pass.
pub const ENTRY_FLUX: &str = "flux";
/// Entry of the pass that writes the results in metres.
pub const ENTRY_FINISH: &str = "finish";
/// Program ids (name the cached pipelines).
pub const PROGRAM_WEATHER: &str = "erosion.thermal_erosion.weather";
pub const PROGRAM_FLUX: &str = "erosion.thermal_erosion.flux";
pub const PROGRAM_FINISH: &str = "erosion.thermal_erosion.finish";
/// Bytes of the uniform block (`ThermalUniforms` in the WGSL).
pub const UNIFORM_BYTES: usize = 16;
/// Words of the table (`tab` in the WGSL).
pub const TABLE_WORDS: usize = 27;
/// Steps sent to the GPU between two checkpoints.
pub const BATCH: u32 = 4;
/// Quanta per metre (the CPU kernel's `talus::Q`).
pub const Q: f64 = 65536.0;
/// Largest height span of a window in quanta (2^30, 16384 m): every word stays far inside i32.
pub const MAX_SPAN_Q: i64 = 1 << 30;
/// Local pyramid factors of the tile phase (plan 3.11: 1/4, 1/2, full).
pub const LEVELS: [u32; 3] = [4, 2, 1];

/// Largest magnitude of a quantised height (the CPU's `MAX_Q`).
const MAX_Q: f64 = 5.6e14;
/// Relative tolerance for "the same pixel size" (the pack's `PX_EPS`).
const PX_EPS: f64 = 1e-9;
const FLAG_ERODE: u32 = 1;
const FLAG_AREA: u32 = 2;
const FLAG_REMOVAL: u32 = 4;

/// Tolerance of plan 2.10 for Jacobi iterations (thermal).
pub const THERMAL_TOL: GpuTol = GpuTol {
    max_abs: 1e-3,
    rms: 1e-4,
    outlier_fraction: 1e-4,
};

static OUTPUTS: &[GpuOutput] = &[
    GpuOutput {
        id: "height",
        scale: TolScale::HeightRange,
        tol: THERMAL_TOL,
    },
    GpuOutput {
        id: "debris",
        scale: TolScale::HeightRange,
        tol: THERMAL_TOL,
    },
    GpuOutput {
        id: "wear",
        scale: TolScale::One,
        tol: THERMAL_TOL,
    },
    GpuOutput {
        id: "soil_flow",
        scale: TolScale::One,
        tol: THERMAL_TOL,
    },
    // a mask set: `debris` (0..1) and `debris_depth` (metres, within the height tolerance)
    GpuOutput {
        id: "masks",
        scale: TolScale::One,
        tol: THERMAL_TOL,
    },
];

/// The kernel spec of `erosion.thermal_erosion`: impl_version 2 of the node, kernel version 1,
/// eight scratch layers (two state pairs, the weathered debris, the start surface, two masks).
pub static THERMAL_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: OUTPUTS,
    min_px: MIN_PX_FILTER,
    scratch_layers: 8,
    ..GpuKernelSpec::new("erosion.thermal_erosion", 2, 1)
};

/// How bedrock turns into debris (the CPU's `talus::Mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Talus,
    Collapse,
}

/// Settings of the two-layer kernel (the CPU's `talus::ThermalCfg`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cfg {
    /// Rest slope of debris (tan).
    pub talus: f64,
    /// Bedrock steeper than this (tan) weathers.
    pub cliff: f64,
    /// Fraction of the excess slope moved per step (0..0.2).
    pub rate: f64,
    /// Fraction of the bedrock excess that weathers per step (Talus mode).
    pub weather: f64,
    pub mode: Mode,
    pub erode_bedrock: bool,
    /// 0..1: preference for `direction`.
    pub anisotropy: f64,
    /// Unit vector (east, north) of the preferred direction.
    pub direction: [f64; 2],
    /// Fraction of the debris taken away per step where the removal mask is 1.
    pub removal_rate: f64,
}

impl Cfg {
    /// Talus mode, bedrock weathering at the talus angle, no anisotropy, no removal (the
    /// CPU's `ThermalCfg::talus`).
    pub fn talus(talus_tan: f64, rate: f64) -> Self {
        Cfg {
            talus: talus_tan,
            cliff: talus_tan,
            rate,
            weather: 0.5,
            mode: Mode::Talus,
            erode_bedrock: true,
            anisotropy: 0.0,
            direction: [1.0, 0.0],
            removal_rate: 0.0,
        }
    }
}

/// The node's settings (the CPU's `thermal::settings` of Thermal Erosion).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub iterations: u32,
    pub detail: u32,
    pub cfg: Cfg,
    pub mask_depth: f32,
}

fn tan_deg(deg: f64) -> f64 {
    fmath::tan64(fmath::to_radians64(deg.clamp(0.0, 89.0)))
}

fn compass(deg: f64) -> [f64; 2] {
    let (s, c) = fmath::sin_cos64(fmath::to_radians64(deg));
    [s, c]
}

/// The settings of Thermal Erosion from its params, read like the node.
pub fn settings(p: &Params) -> Result<Settings, NodeError> {
    let iterations = p.int("iterations")?.clamp(1, 2000) as u32;
    let detail = p.int("talus_detail")?.clamp(0, 16) as u32;
    let mask_depth = p.float32("mask_depth")?.max(1e-3);
    let talus = tan_deg(p.angle_deg("talus")?);
    let cfg = Cfg {
        talus,
        cliff: talus,
        rate: p.float("rate")?.clamp(0.0, 0.2),
        weather: p.float("weathering")?.clamp(0.0, 1.0),
        mode: if p.choice("mode")? == "collapse" {
            Mode::Collapse
        } else {
            Mode::Talus
        },
        erode_bedrock: p.bool("erode_bedrock")?,
        anisotropy: p.float("anisotropy")?.clamp(0.0, 1.0),
        direction: compass(p.angle_deg("direction")?),
        removal_rate: p.float("removal_rate")?.clamp(0.0, 1.0),
    };
    Ok(Settings {
        iterations,
        detail,
        cfg,
        mask_depth,
    })
}

/// D8 offsets (E, N, W, S, NE, NW, SW, SE) and lengths in pixels, the CPU's order.
pub const D8: [(i32, i32); 8] = [
    (1, 0),
    (0, 1),
    (-1, 0),
    (0, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
    (1, -1),
];
const D8_LEN: [f64; 8] = [
    1.0,
    1.0,
    1.0,
    1.0,
    std::f64::consts::SQRT_2,
    std::f64::consts::SQRT_2,
    std::f64::consts::SQRT_2,
    std::f64::consts::SQRT_2,
];

/// The table of the WGSL (f32 bits) for cells of `px` metres: talus and cliff drops per
/// direction in quanta, flux weights (the CPU's `pre`), weathering factor, removal rate,
/// metres per quantum.
pub fn table(cfg: &Cfg, px: f64) -> [u32; TABLE_WORDS] {
    let a = cfg.anisotropy.clamp(0.0, 1.0);
    let rate = cfg.rate.clamp(0.0, 0.2) / (1.0 + a);
    let mut t = [0u32; TABLE_WORDS];
    for k in 0..8 {
        let d = px * D8_LEN[k];
        t[k] = ((cfg.talus.max(0.0) * d * Q) as f32).to_bits();
        t[8 + k] = ((cfg.cliff.max(0.0) * d * Q) as f32).to_bits();
        let (dx, dy) = (
            f64::from(D8[k].0) / D8_LEN[k],
            f64::from(D8[k].1) / D8_LEN[k],
        );
        let dot = dx * cfg.direction[0] + dy * cfg.direction[1];
        t[16 + k] = ((rate * (1.0 + a * dot).max(0.0) * 0.5) as f32).to_bits();
    }
    let wf = match cfg.mode {
        Mode::Talus => cfg.weather.clamp(0.0, 1.0) * 0.5,
        Mode::Collapse => 0.5,
    };
    t[24] = (wf as f32).to_bits();
    t[25] = (cfg.removal_rate.clamp(0.0, 1.0) as f32).to_bits();
    t[26] = ((1.0 / Q) as f32).to_bits();
    t
}

/// The uniform block for a `w x h` window.
pub fn uniforms(w: u32, h: u32, flags: u32) -> [u8; UNIFORM_BYTES] {
    let mut b = [0u8; UNIFORM_BYTES];
    for (c, v) in b.chunks_exact_mut(4).zip([w, h, flags, 0]) {
        c.copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// Metres to quanta (the CPU's `talus::to_q`: rounded, clamped, non-finite gives 0).
#[inline]
pub fn to_q(m: f64) -> i64 {
    if !m.is_finite() {
        return 0;
    }
    (m * Q).round().clamp(-MAX_Q, MAX_Q) as i64
}

/// Bedrock and debris layers in quanta from a surface and a debris depth (metres), like the
/// CPU's `Layers::from_surface`.
pub fn layers_from_surface(h: &[f32], deb: &[f32]) -> (Vec<i64>, Vec<i64>) {
    let d: Vec<i64> = deb.iter().map(|d| to_q(f64::from(d.max(0.0)))).collect();
    let b = h
        .iter()
        .zip(&d)
        .map(|(h, d)| to_q(f64::from(*h)) - d)
        .collect();
    (b, d)
}

/// A window of the GPU kernel: `w x h` cells of `px` metres, with optional masks (0..1, one
/// value per cell).
#[derive(Clone, Copy, Debug)]
pub struct Window<'a> {
    pub w: u32,
    pub h: u32,
    pub px: f64,
    pub area: Option<&'a [f32]>,
    pub removal: Option<&'a [f32]>,
}

impl Window<'_> {
    fn cells(&self) -> usize {
        self.w as usize * self.h as usize
    }
}

/// The buffers of a finished run on the device.
struct Ran {
    cur: (GpuBuf, GpuBuf),
    free: (GpuBuf, GpuBuf),
    s0: GpuBuf,
    tab: GpuBuf,
    area: GpuBuf,
    removal: GpuBuf,
    u: [u8; UNIFORM_BYTES],
    off: i64,
}

fn words_of(v: &[i64], off: i64) -> Vec<u32> {
    v.iter().map(|x| (x - off) as i32 as u32).collect()
}

/// Checks that the layers and the masks have one value per cell of the window.
fn validate_window(win: &Window, bed: &[i64], deb: &[i64]) -> Result<(), GpuError> {
    let n = win.cells();
    if n == 0 {
        return Err(invalid("thermal: empty window"));
    }
    if bed.len() != n || deb.len() != n {
        return Err(invalid("thermal: layers do not match the window"));
    }
    for (m, what) in [(win.area, "area"), (win.removal, "removal")] {
        if m.is_some_and(|m| m.len() != n) {
            return Err(invalid(format!(
                "thermal: {what} does not match the window"
            )));
        }
    }
    Ok(())
}

/// The offset subtracted from the heights so they fit in 32-bit words (the middle of their
/// range). `Unsupported` when the debris or the range of the window is wider than
/// [`MAX_SPAN_Q`].
fn window_offset(bed: &[i64], deb: &[i64]) -> Result<i64, GpuError> {
    let mut lo = i64::MAX;
    let mut hi = i64::MIN;
    for (b, d) in bed.iter().zip(deb) {
        let s = b + d;
        lo = lo.min(s).min(*b);
        hi = hi.max(s);
        if *d < 0 || *d > MAX_SPAN_Q {
            return Err(GpuError::Unsupported);
        }
    }
    if hi - lo > MAX_SPAN_Q {
        return Err(GpuError::Unsupported);
    }
    Ok(lo + (hi - lo) / 2)
}

/// The flag word of the uniforms: bedrock erosion, area mask, removal mask.
fn run_flags(cfg: &Cfg, win: &Window) -> u32 {
    let mut flags = 0;
    if cfg.erode_bedrock {
        flags |= FLAG_ERODE;
    }
    if win.area.is_some() {
        flags |= FLAG_AREA;
    }
    if win.removal.is_some() {
        flags |= FLAG_REMOVAL;
    }
    flags
}

/// Uploads the layers and runs `steps` steps of the two-layer kernel on the GPU.
fn steps_on_gpu(
    gx: &mut dyn GpuCtx,
    win: &Window,
    cfg: &Cfg,
    bed: &[i64],
    deb: &[i64],
    steps: u32,
) -> Result<Ran, GpuError> {
    validate_window(win, bed, deb)?;
    let off = window_offset(bed, deb)?;
    let s0: Vec<u32> = bed
        .iter()
        .zip(deb)
        .map(|(b, d)| (b + d - off) as i32 as u32)
        .collect();
    let u = uniforms(win.w, win.h, run_flags(cfg, win));
    let bits = |m: &[f32]| m.iter().map(|v| v.to_bits()).collect::<Vec<u32>>();
    let tab = gx.upload_raw(&table(cfg, win.px))?;
    let area = gx.upload_raw(&win.area.map_or(vec![0], bits))?;
    let removal = gx.upload_raw(&win.removal.map_or(vec![0], bits))?;
    let s0b = gx.upload_raw(&s0)?;
    let mut cur = (
        gx.upload_raw(&words_of(bed, off))?,
        gx.upload_raw(&words_of(deb, 0))?,
    );
    let mut nxt = (gx.alloc(win.w, win.h, 1)?, gx.alloc(win.w, win.h, 1)?);
    let deb1 = gx.alloc(win.w, win.h, 1)?;
    let src = [wgsl::COMMON, THERMAL_WGSL];
    let pw = gx.program(PROGRAM_WEATHER, &src, ENTRY_WEATHER)?;
    let pf = gx.program(PROGRAM_FLUX, &src, ENTRY_FLUX)?;
    let grid = [win.w, win.h];
    for i in 0..steps {
        let binds = [
            GpuBind::read(tab),
            GpuBind::read(area),
            GpuBind::read(removal),
            GpuBind::read(cur.0),
            GpuBind::read(cur.1),
            GpuBind::read_write(deb1),
            GpuBind::read_write(nxt.0),
            GpuBind::read_write(nxt.1),
        ];
        gx.dispatch_rows(pw, &binds, &u, grid)?;
        gx.dispatch_rows(pf, &binds, &u, grid)?;
        std::mem::swap(&mut cur, &mut nxt);
        if (i + 1) % BATCH == 0 || i + 1 == steps {
            gx.checkpoint()?;
        }
    }
    Ok(Ran {
        cur,
        free: nxt,
        s0: s0b,
        tab,
        area,
        removal,
        u,
        off,
    })
}

/// `steps` steps of the two-layer kernel on the GPU from `bed` and `deb` (quanta) on `win`;
/// returns the change of the surface and the debris depth in metres, per cell (f32, the
/// CPU's `from_q(..) as f32`).
pub fn relax(
    gx: &mut dyn GpuCtx,
    win: &Window,
    cfg: &Cfg,
    bed: &[i64],
    deb: &[i64],
    steps: u32,
) -> Result<(Vec<f32>, Vec<f32>), GpuError> {
    let r = steps_on_gpu(gx, win, cfg, bed, deb, steps)?;
    let pz = gx.program(PROGRAM_FINISH, &[wgsl::COMMON, THERMAL_WGSL], ENTRY_FINISH)?;
    let binds = [
        GpuBind::read(r.tab),
        GpuBind::read(r.area),
        GpuBind::read(r.removal),
        GpuBind::read(r.cur.0),
        GpuBind::read(r.cur.1),
        GpuBind::read_write(r.s0),
        GpuBind::read_write(r.free.0),
        GpuBind::read_write(r.free.1),
    ];
    gx.dispatch_rows(pz, &binds, &r.u, [win.w, win.h])?;
    let reg = Region::on_grid(win.px, 0, 0, win.w, win.h);
    let dh = gx.readback(r.free.0, FieldKind::Height, reg)?;
    let d = gx.readback(r.free.1, FieldKind::Height, reg)?;
    Ok((dh.data().to_vec(), d.data().to_vec()))
}

/// Like [`relax`] but reads back the integer layers `(bed, deb)` in quanta (tests, mass).
pub fn relax_layers(
    gx: &mut dyn GpuCtx,
    win: &Window,
    cfg: &Cfg,
    bed: &[i64],
    deb: &[i64],
    steps: u32,
) -> Result<(Vec<i64>, Vec<i64>), GpuError> {
    let r = steps_on_gpu(gx, win, cfg, bed, deb, steps)?;
    let reg = Region::on_grid(win.px, 0, 0, win.w, win.h);
    let b = gx.readback(r.cur.0, FieldKind::Height, reg)?;
    let d = gx.readback(r.cur.1, FieldKind::Height, reg)?;
    let int = |f: &Field, off: i64| -> Vec<i64> {
        f.data()
            .iter()
            .map(|v| i64::from(v.to_bits() as i32) + off)
            .collect()
    };
    Ok((int(&b, r.off), int(&d, 0)))
}

// ---- host side: the node's sampling and pyramid (copies of the pack's `common` helpers) ----

fn same_px(a: f64, b: f64) -> bool {
    (a - b).abs() <= PX_EPS * a.abs().max(b.abs())
}

/// The levels of the local pyramid (the pack's `local_levels`).
pub fn local_levels(px: f64, px_s: f64) -> Vec<u32> {
    LEVELS
        .iter()
        .copied()
        .filter(|f| *f == 1 || px * f64::from(*f) < px_s * (1.0 - 1e-6))
        .collect()
}

fn onto(f: &Field, r: Region) -> Field {
    let filter = if same_px(f.region.px, r.px) {
        Filter::Nearest
    } else if r.px > f.region.px {
        Filter::Area
    } else {
        Filter::CatmullRom
    };
    resample(f, r, filter)
}

fn onto_linear(f: &Field, r: Region) -> Field {
    let filter = if same_px(f.region.px, r.px) {
        Filter::Nearest
    } else if r.px > f.region.px {
        Filter::Area
    } else {
        Filter::Bilinear
    };
    resample(f, r, filter)
}

fn mask_on(f: &Field, r: Region) -> Vec<f32> {
    onto_linear(f, r)
        .data()
        .iter()
        .map(|v| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        })
        .collect()
}

fn finite_copy(f: &Field) -> Vec<f32> {
    f.data()
        .iter()
        .step_by(f.channels.max(1) as usize)
        .map(|v| if v.is_finite() { *v } else { 0.0 })
        .collect()
}

fn crop_vec(v: &[f32], from: Region, to: Region) -> Result<Vec<f32>, NodeError> {
    let [ox, oy] = from
        .offset_of(&to)
        .ok_or_else(|| NodeError::Contract(format!("crop: {to:?} is not inside {from:?}")))?;
    let (fw, tw) = (from.w as usize, to.w as usize);
    let mut out = Vec::with_capacity(to.pixel_count() as usize);
    for y in 0..to.h as usize {
        let s = (oy as usize + y) * fw + ox as usize;
        out.extend_from_slice(&v[s..s + tw]);
    }
    Ok(out)
}

fn box_down(v: &[f32], r: Region, factor: u32) -> Result<(Vec<f32>, Region), NodeError> {
    if factor <= 1 {
        return Ok((v.to_vec(), r));
    }
    let f = Field::from_vec(FieldKind::Scalar, r, 1, v)?;
    let d = downsample(&f, factor)?;
    let reg = d.region;
    Ok((d.data().to_vec(), reg))
}

fn up_linear(v: &[f32], from: Region, to: Region) -> Result<Vec<f32>, NodeError> {
    let f = Field::from_vec(FieldKind::Scalar, from, 1, v)?;
    Ok(onto_linear(&f, to).data().to_vec())
}

fn soft_mask(v: f32, scale: f32) -> f32 {
    if v.is_nan() || scale.is_nan() || v <= 0.0 || scale <= 0.0 {
        return 0.0;
    }
    1.0 - fmath::exp(-v / scale)
}

/// The pass-through masks of the `masks` input on `r`, plus `extra` (the pack's `mask_set`).
fn mask_set(
    input: Option<&MaskSet>,
    r: Region,
    extra: Vec<(&'static str, Field)>,
) -> Result<MaskSet, NodeError> {
    let mut out = MaskSet::default();
    if let Some(m) = input {
        for (k, f) in &m.maps {
            let c = if f.region == r {
                f.clone()
            } else {
                Arc::new(onto_linear(f, r))
            };
            out.maps.insert(k.clone(), c);
        }
    }
    for (k, f) in extra {
        out.insert(k, Arc::new(f))?;
    }
    Ok(out)
}

/// Runs `f` in the evaluation pool (`GpuCtx::cpu`) and returns its result.
fn on_cpu<T: Send>(
    gx: &mut dyn GpuCtx,
    f: impl FnOnce() -> Result<T, NodeError> + Send,
) -> Result<T, GpuError> {
    let mut f = Some(f);
    let mut out = None;
    gx.cpu(&mut || {
        if let Some(f) = f.take() {
            out = Some(f());
        }
    });
    out.ok_or_else(|| invalid("thermal: host step did not run"))?
        .map_err(|e| match e {
            NodeError::Cancelled => GpuError::Cancelled,
            e => invalid(format!("thermal: {e}")),
        })
}

/// The state of `prepare` the tile phase reads.
struct State<'a> {
    delta: &'a Field,
    debris: &'a Field,
    wear: &'a Field,
    soil: &'a Field,
}

impl<'a> State<'a> {
    /// The four fields of the `prepare` state.
    fn from_ctx(ctx: &'a EvalCtx) -> Result<Self, GpuError> {
        let field = |id: &str| ctx.global_field(id).ok_or_else(|| missing("prepare state"));
        Ok(State {
            delta: field("delta")?,
            debris: field("debris")?,
            wear: field("wear")?,
            soil: field("soil")?,
        })
    }
}

/// One level of the local pyramid made on the host: window, set-up and the start layers.
struct LevelSetup {
    wj: Region,
    area: Option<Vec<f32>>,
    removal: Option<Vec<f32>>,
    base: Vec<f32>,
    start: Vec<f32>,
    deb_s: Vec<f32>,
    bed: Vec<i64>,
    deb: Vec<i64>,
}

/// The last level of the local pyramid: `(window, height, debris, local change)`.
type Local = (Region, Vec<f32>, Vec<f32>, Vec<f32>);

/// The tile phase of the detail path.
fn local_passes(
    gx: &mut dyn GpuCtx,
    st: &State,
    s: &Settings,
    r: Region,
    hin: &Field,
    area: Option<&Field>,
    removal: Option<&Field>,
) -> Result<Local, GpuError> {
    let w = hin.region;
    if !w.contains_region(&r) || !w.is_aligned(LEVELS[0]) {
        return Err(invalid(format!(
            "erosion.thermal_erosion: input region {w:?} is not aligned to {} around {r:?}",
            LEVELS[0]
        )));
    }
    let levels = local_levels(r.px, st.delta.region.px);
    let (in_w, area_w, rem_w) = on_cpu(gx, || {
        Ok((
            finite_copy(hin),
            area.map(|f| mask_on(f, w)),
            removal.map(|f| mask_on(f, w)),
        ))
    })?;
    let mut prev: Option<(Region, Vec<f32>, Vec<f32>)> = None;
    let mut last = None;
    for (li, &f) in levels.iter().enumerate() {
        gx.checkpoint()?;
        let p = prev.take();
        let (in_w, area_w, rem_w) = (&in_w, &area_w, &rem_w);
        let ls = on_cpu(gx, move || {
            let (in_j, wj) = box_down(in_w, w, f)?;
            let area = area_w
                .as_ref()
                .map(|a| box_down(a, w, f))
                .transpose()?
                .map(|x| x.0);
            let removal = rem_w
                .as_ref()
                .map(|a| box_down(a, w, f))
                .transpose()?
                .map(|x| x.0);
            let delta = onto(st.delta, wj);
            let deb_s = onto_linear(st.debris, wj).data().to_vec();
            let n = wj.pixel_count() as usize;
            let base: Vec<f32> = (0..n).map(|i| in_j[i] + delta.data()[i]).collect();
            let mut start = base.clone();
            let mut deb: Vec<f32> = deb_s.iter().map(|d| d.max(0.0)).collect();
            if let Some((pr, pl, pd)) = &p {
                let up = up_linear(pl, *pr, wj)?;
                let upd = up_linear(pd, *pr, wj)?;
                for i in 0..n {
                    start[i] += up[i];
                    deb[i] = (deb[i] + upd[i]).max(0.0);
                }
            }
            let (bed, debq) = layers_from_surface(&start, &deb);
            Ok(LevelSetup {
                wj,
                area,
                removal,
                base,
                start,
                deb_s,
                bed,
                deb: debq,
            })
        })?;
        let win = Window {
            w: ls.wj.w,
            h: ls.wj.h,
            px: ls.wj.px,
            area: ls.area.as_deref(),
            removal: ls.removal.as_deref(),
        };
        let (dh, d) = relax(gx, &win, &s.cfg, &ls.bed, &ls.deb, s.detail)?;
        let n = ls.wj.pixel_count() as usize;
        let h: Vec<f32> = (0..n).map(|i| ls.start[i] + dh[i]).collect();
        let local: Vec<f32> = h.iter().zip(&ls.base).map(|(a, b)| a - b).collect();
        if li + 1 == levels.len() {
            last = Some((ls.wj, h, d, local));
        } else {
            let local_deb: Vec<f32> = d
                .iter()
                .zip(&ls.deb_s)
                .map(|(a, b)| a - b.max(0.0))
                .collect();
            prev = Some((ls.wj, local, local_deb));
        }
    }
    last.ok_or_else(|| invalid("thermal: no pyramid level"))
}

/// The outputs of the tile phase on the region (one value per pixel).
struct Outputs {
    height: Vec<f32>,
    debris: Vec<f32>,
    wear: Option<Vec<f32>>,
    soil: Option<Vec<f32>>,
    masks: Option<MaskSet>,
}

/// True when the tile phase of a request on `r` runs the detail steps (the CPU's test).
pub fn detail_path(detail: u32, r_px: f64, px_s: f64, level: LevelInfo) -> bool {
    !(detail == 0 || same_px(r_px, px_s) || r_px > px_s || !level.is_final)
}

fn missing(what: &str) -> GpuError {
    invalid(format!("erosion.thermal_erosion: no {what}"))
}

fn compute(ctx: &EvalCtx, gx: &mut dyn GpuCtx, s: &Settings) -> Result<Outputs, GpuError> {
    let r = ctx.region();
    let st = State::from_ctx(ctx)?;
    let hin = ctx
        .field("height")
        .ok_or_else(|| missing("input `height`"))?;
    let (want_wear, want_soil) = (ctx.wants("wear"), ctx.wants("soil_flow"));
    let masks_in = ctx.wants("masks").then(|| ctx.masks("masks"));
    let n = r.pixel_count() as usize;
    let (height, debris, local) = if detail_path(s.detail, r.px, st.delta.region.px, ctx.level()) {
        let (w, h, d, l) =
            local_passes(gx, &st, s, r, hin, ctx.field("area"), ctx.field("removal"))?;
        on_cpu(gx, || {
            Ok((
                crop_vec(&h, w, r)?,
                crop_vec(&d, w, r)?,
                crop_vec(&l, w, r)?,
            ))
        })?
    } else {
        let st = &st;
        on_cpu(gx, move || {
            let a = onto(hin, r);
            let d = onto(st.delta, r);
            let h: Vec<f32> = a
                .data()
                .iter()
                .zip(d.data())
                .map(|(x, y)| if x.is_finite() { x + y } else { *y })
                .collect();
            let deb = onto_linear(st.debris, r);
            let deb: Vec<f32> = deb.data().iter().map(|v| v.max(0.0)).collect();
            Ok((h, deb, vec![0.0; n]))
        })?
    };
    let md = s.mask_depth;
    let (wear, soil, masks) = on_cpu(gx, || {
        let wear = want_wear.then(|| {
            let wear_s = onto_linear(st.wear, r);
            (0..n)
                .map(|i| fmath::saturate((wear_s.data()[i].max(0.0) + (-local[i]).max(0.0)) / md))
                .collect()
        });
        let soil = want_soil.then(|| {
            onto_linear(st.soil, r)
                .data()
                .iter()
                .map(|v| soft_mask(*v, md))
                .collect()
        });
        let masks = match masks_in {
            Some(input) => {
                let deb_mask: Vec<f32> = debris.iter().map(|d| fmath::saturate(d / md)).collect();
                let deb_f = Field::from_vec(FieldKind::Height, r, 1, &debris)?;
                let deb_mask_f = Field::from_vec(FieldKind::Mask, r, 1, &deb_mask)?;
                Some(mask_set(
                    input,
                    r,
                    vec![("debris", deb_mask_f), ("debris_depth", deb_f)],
                )?)
            }
            None => None,
        };
        Ok((wear, soil, masks))
    })?;
    Ok(Outputs {
        height,
        debris,
        wear,
        soil,
        masks,
    })
}

/// The GPU kernel of `erosion.thermal_erosion` (tile phase of a Global node).
pub struct ThermalKernel;

impl GpuKernel for ThermalKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        &THERMAL_KSPEC
    }

    /// False without detail steps, on refine levels that are not the final one (no detail
    /// steps there either) and for settings the CPU refuses (module docs).
    fn supports(&self, p: &Params, _q: Quality, l: LevelInfo, _c: &GpuCaps) -> bool {
        l.is_final && settings(p).is_ok_and(|s| s.detail > 0)
    }

    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let s = settings(ctx.p()).map_err(|e| invalid(format!("thermal: {e}")))?;
        let o = compute(ctx, gx, &s)?;
        let field = |kind, v: Vec<f32>| {
            Field::from_vec(kind, r, 1, &v).map_err(|e| invalid(format!("thermal: {e}")))
        };
        let height = field(FieldKind::Height, o.height)?;
        let debris = field(FieldKind::Height, o.debris)?;
        let wear = o.wear.map(|v| field(FieldKind::Mask, v)).transpose()?;
        let soil = o.soil.map(|v| field(FieldKind::Mask, v)).transpose()?;
        if ctx.wants("height") {
            ctx.set("height", height);
        }
        if ctx.wants("debris") {
            ctx.set("debris", debris);
        }
        if let Some(f) = wear {
            ctx.set("wear", f);
        }
        if let Some(f) = soil {
            ctx.set("soil_flow", f);
        }
        if let Some(m) = o.masks {
            ctx.set("masks", m);
        }
        Ok(())
    }
}

/// The one instance of [`ThermalKernel`].
pub static THERMAL_KERNEL: ThermalKernel = ThermalKernel;

/// Attaches the kernel of `erosion.thermal_erosion`.
pub(crate) fn attach(reg: &mut GpuRegistry) {
    reg.attach(&THERMAL_KERNEL);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::gpu::types::AdapterKind;
    use terrane_core::params::ParamValue;
    use terrane_pack_erosion::talus;
    use terrane_pack_erosion::thermal as node;

    fn defaults() -> Params {
        Params::defaults(node::THERMAL_SPEC.params)
    }

    fn caps() -> GpuCaps {
        GpuCaps::portable("test", AdapterKind::Software)
    }

    fn cfg_of(c: &talus::ThermalCfg) -> Cfg {
        Cfg {
            talus: c.talus,
            cliff: c.cliff,
            rate: c.rate,
            weather: c.weather,
            mode: match c.mode {
                talus::Mode::Talus => Mode::Talus,
                talus::Mode::Collapse => Mode::Collapse,
            },
            erode_bedrock: c.erode_bedrock,
            anisotropy: c.anisotropy,
            direction: c.direction,
            removal_rate: c.removal_rate,
        }
    }

    #[test]
    fn spec_is_valid_and_matches_the_node() {
        assert!(THERMAL_KSPEC.problems().is_empty());
        let n = &node::THERMAL_SPEC;
        assert_eq!(THERMAL_KSPEC.type_id, n.type_id);
        assert_eq!(THERMAL_KSPEC.for_impl_version, n.impl_version);
        for o in THERMAL_KSPEC.outputs {
            assert!(n.outputs.iter().any(|no| no.id == o.id), "{}", o.id);
        }
        assert!(THERMAL_KSPEC.produces("masks"));
        assert_eq!(THERMAL_KSPEC.outputs.len(), n.outputs.len());
        assert_eq!(THERMAL_KERNEL.spec().type_id, n.type_id);
    }

    #[test]
    fn settings_are_read_like_the_node() {
        let base = defaults();
        let sets = [
            base.clone(),
            base.clone()
                .with("mode", ParamValue::Enum("collapse".into()))
                .with("anisotropy", ParamValue::Float(0.7))
                .with("direction", ParamValue::Angle(123.0))
                .with("talus", ParamValue::Angle(12.0)),
            base.clone()
                .with("erode_bedrock", ParamValue::Bool(false))
                .with("removal_rate", ParamValue::Float(0.9))
                .with("talus_detail", ParamValue::Int(0))
                .with("rate", ParamValue::Float(5.0)),
        ];
        for p in &sets {
            let a = settings(p).unwrap();
            let b = node::settings(p, node::Variant::Thermal).unwrap();
            assert_eq!(a.iterations, b.iterations);
            assert_eq!(a.detail, b.detail);
            assert_eq!(a.mask_depth.to_bits(), b.mask_depth.to_bits());
            assert_eq!(a.cfg, cfg_of(&b.cfg));
            assert_eq!(
                THERMAL_KERNEL.supports(p, Quality::Preview, LevelInfo::FINAL, &caps()),
                b.detail > 0
            );
        }
        let mut bad = defaults();
        bad.remove("talus");
        assert!(settings(&bad).is_err());
        assert!(!THERMAL_KERNEL.supports(&bad, Quality::Preview, LevelInfo::FINAL, &caps()));
    }

    #[test]
    fn host_helpers_match_the_node() {
        assert_eq!(node::halo_px(4), 2 * 4 * 7 + 2 * LEVELS[0] + 8);
        assert_eq!(local_levels(1.0, 16.0), vec![4, 2, 1]);
        assert_eq!(local_levels(4.0, 16.0), vec![2, 1]);
        assert_eq!(local_levels(16.0, 16.0), vec![1]);
        for m in [0.0, 1.0, -2.5, 1234.567, f64::NAN, 1e30] {
            assert_eq!(to_q(m), talus::to_q(m), "{m}");
        }
        let h = [10.0f32, -3.5, 7.25, f32::NAN];
        let d = [0.0f32, 1.0, -2.0, 3.0];
        let (b, q) = layers_from_surface(&h, &d);
        let l = talus::Layers::from_surface(&h, &d);
        assert_eq!((b, q), (l.bed, l.deb));
        assert!(detail_path(4, 1.0, 4.0, LevelInfo::FINAL));
        assert!(!detail_path(0, 1.0, 4.0, LevelInfo::FINAL));
        assert!(!detail_path(4, 4.0, 4.0, LevelInfo::FINAL));
        assert!(!detail_path(4, 8.0, 4.0, LevelInfo::FINAL));
        let not_final = LevelInfo {
            ratio_to_parent: 4,
            is_final: false,
        };
        assert!(!detail_path(4, 1.0, 4.0, not_final));
        assert!(!THERMAL_KERNEL.supports(&defaults(), Quality::Final, not_final, &caps()));
        assert!(THERMAL_KERNEL.supports(&defaults(), Quality::Final, LevelInfo::FINAL, &caps()));
        assert_eq!(soft_mask(0.0, 1.0), 0.0);
        assert!((soft_mask(1e9, 1.0) - 1.0).abs() < 1e-6);
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let v: Vec<f32> = (0..16).map(|i| i as f32).collect();
        let (dv, dr) = box_down(&v, r, 2).unwrap();
        assert_eq!(dv, vec![2.5, 4.5, 10.5, 12.5]);
        assert_eq!(up_linear(&dv, dr, r).unwrap().len(), 16);
        assert_eq!(
            crop_vec(&v, r, Region::on_grid(1.0, 1, 1, 2, 2)).unwrap(),
            vec![5.0, 6.0, 9.0, 10.0]
        );
        assert!(crop_vec(&v, r, Region::on_grid(1.0, 3, 3, 2, 2)).is_err());
    }

    #[test]
    fn table_holds_the_cpu_constants() {
        let mut c = Cfg::talus(0.5, 0.15);
        c.anisotropy = 0.5;
        c.direction = [1.0, 0.0];
        c.removal_rate = 0.25;
        let t = table(&c, 2.0);
        let f = |i: usize| f32::from_bits(t[i]);
        // talus drop east: 0.5 * 2 m in quanta; diagonal sqrt 2 longer
        assert_eq!(f(0), 65536.0);
        assert!((f(4) - 65536.0 * std::f32::consts::SQRT_2).abs() < 1.0);
        // flux weights: rate / (1 + a) * (1 + a * dot) / 2; east is preferred, west is not
        assert!((f(16) - 0.15 / 1.5 * 1.5 * 0.5).abs() < 1e-7);
        assert!((f(18) - 0.15 / 1.5 * 0.5 * 0.5).abs() < 1e-7);
        assert!((f(24) - 0.25).abs() < 1e-7);
        assert!((f(25) - 0.25).abs() < 1e-7);
        assert_eq!(f(26), 1.0 / 65536.0);
        c.mode = Mode::Collapse;
        assert_eq!(f32::from_bits(table(&c, 2.0)[24]), 0.5);
    }

    #[test]
    fn wgsl_uses_no_transcendental_and_matches_the_layout() {
        let code: String = THERMAL_WGSL
            .lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        for bad in ["sin(", "cos(", "f64", "exp(", "pow(", "tan(", "log("] {
            assert!(!code.contains(bad), "{bad}");
        }
        let members = code
            .split("struct ThermalUniforms {")
            .nth(1)
            .and_then(|s| s.split("};").next())
            .unwrap()
            .matches(':')
            .count();
        assert_eq!(members * 4, UNIFORM_BYTES);
        for e in [ENTRY_WEATHER, ENTRY_FLUX, ENTRY_FINISH] {
            assert!(code.contains(&format!("fn {e}(")), "{e}");
        }
        assert!(code.contains("tab[26]"));
        assert!(!code.contains(&format!("tab[{TABLE_WORDS}]")));
        // eight storage buffers at most
        assert_eq!(code.matches("var<storage").count(), 8);
        let u = uniforms(5, 6, 3);
        assert_eq!(&u[..12], &[5, 0, 0, 0, 6, 0, 0, 0, 3, 0, 0, 0]);
    }
}
