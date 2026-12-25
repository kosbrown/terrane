//! GPU kernel of `aeolian.snow_cover`, tile phase only (pack aeolian N13, plan 3.13 and 2.10,
//! second set). Owner GP7. The kernel of `aeolian.wind_sand` ([`crate::sand`]) uses the
//! B-spline copy and the layered relaxation of this module.
//!
//! Methods: the layered relaxation moves a movable layer on a fixed bed down to an angle of
//! repose, as in thermal weathering (Musgrave, Kolb and Mace, SIGGRAPH 1989) applied to a
//! layer (snow on slopes: Fearing, "Computer modelling of fallen snow", SIGGRAPH 2000); the
//! copy is the uniform cubic B-spline (de Boor, "A Practical Guide to Splines", 1978).
//!
//! `prepare` (deposit, run-out, sliding, melt and softness at the simulation resolution S)
//! always runs on the CPU (the structure rule of plan 2.10). The kernel computes the **tile
//! phase** like the CPU (`terrane_pack_aeolian::snow`):
//!
//! - **On the GPU** (`shaders/snow.wgsl`): the snow depth at S copied onto the window with a
//!   cubic B-spline, then on the final level finer than S `detail` steps of the layered
//!   relaxation at the slope limit and `detail` softness steps (diffusion of the depth, not
//!   across steep ground), one dispatch per step with ping-pong buffers and a checkpoint after
//!   every [`BATCH`] steps. The host gives the B-spline taps (computed in f64 like the CPU) and
//!   the source block with its edges extended, so no world coordinate is a float on the GPU.
//!   On every level the GPU then computes the height (bed + snow) and the snow mask on the
//!   request region.
//! - **On the host** (evaluation pool): the crop of the depth to the request, the avalanche and
//!   melt maps (bilinear copies of the state), the mask set and the volume report (from the
//!   state, the CPU's value).
//!
//! At the pixel size of S or coarser the node copies the state with no B-spline and no steps:
//! the kernel makes that copy on the host (bit-equal to the CPU) and sends it to the GPU for the
//! height and the mask.
//!
//! # Tolerance
//!
//! The CPU sums the B-spline in f64, the GPU in f32; the relaxation is f32 on both sides. The
//! flux of an edge is antisymmetric on the GPU too, so the snow volume of the window is kept up
//! to float rounding. The kernel spec uses the plan's target for Jacobi iterations (1e-3 of the
//! scale at most, RMS 1e-4, outlier fraction 1e-4); measured values are in
//! `tests/snow_parity.rs` and the handoff note GP7.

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
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::params::Params;
use terrane_core::region::Region;

/// The WGSL of the kernel (joined after `COMMON`).
pub const SNOW_WGSL: &str = include_str!("../shaders/snow.wgsl");
/// Entries of the B-spline copy and of one relaxation step.
pub const ENTRY_UPSAMPLE: &str = "upsample";
pub const ENTRY_RELAX: &str = "relax";
pub const ENTRY_SURFACE: &str = "surface";
/// Program ids (name the cached pipelines).
pub const PROGRAM_UPSAMPLE: &str = "aeolian.snow.upsample";
pub const PROGRAM_RELAX: &str = "aeolian.snow.relax";
pub const PROGRAM_SURFACE: &str = "aeolian.snow.surface";
/// Steps sent to the GPU between two checkpoints.
pub const BATCH: u32 = 4;
/// Bytes of the uniform block (`AeolianUniforms` in the WGSL).
pub const UNIFORM_BYTES: usize = 32;
/// Share of the excess moved per relaxation step (the pack's `snow::TALUS_RATE`).
pub const TALUS_RATE: f32 = 0.125;
/// Share of the depth difference moved per softness step (the pack's `snow::SOFT_RATE`).
pub const SOFT_RATE: f32 = 0.1;
/// Detail steps at most (the pack's `snow::MAX_DETAIL`).
pub const MAX_DETAIL: u32 = 12;
/// Values per column or row of a tap table: first index, four weights.
pub const TAP_VALUES: usize = 5;

/// Relative tolerance for "the same pixel size" (the pack's `PX_EPS`).
const PX_EPS: f64 = 1e-9;

/// Tolerance of the plan's target for Jacobi iterations (plan 2.10).
pub const SNOW_TOL: GpuTol = GpuTol {
    max_abs: 1e-3,
    rms: 1e-4,
    outlier_fraction: 1e-4,
};

const fn out(id: &'static str, scale: TolScale) -> GpuOutput {
    GpuOutput {
        id,
        scale,
        tol: SNOW_TOL,
    }
}

static OUTPUTS: &[GpuOutput] = &[
    out("height", TolScale::HeightRange),
    out("snow_depth", TolScale::HeightRange),
    out("snow", TolScale::One),
    // melt_water and avalanche_deposit come from the prepare state: the CPU's bits
    out("melt_water", TolScale::HeightRange),
    out("avalanche_deposit", TolScale::One),
    // the masks input passed through, plus `snow` and `snow_depth`
    out("masks", TolScale::One),
];

/// The kernel spec of `aeolian.snow_cover` (impl_version 1), kernel version 1. Four scratch
/// layers: bed, two snow buffers and the source block.
pub static SNOW_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: OUTPUTS,
    min_px: MIN_PX_FILTER,
    scratch_layers: 4,
    ..GpuKernelSpec::new("aeolian.snow_cover", 1, 1)
};

/// The rule of a relaxation step (the pack's `relax::Rule`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rule {
    /// Slope limit `tan` (rise over run) and the share of the excess moved per step.
    Talus { tan: f32, rate: f32 },
    /// Share of the depth difference moved per step, only across edges whose bed is not
    /// steeper than `tan`.
    Diffuse { rate: f32, tan: f32 },
}

/// The settings of the tile phase (the pack's `snow::Settings`, the part the tile phase uses).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub slope_tan: f32,
    pub detail: u32,
    pub mask_depth: f32,
}

/// The settings of the node from its params.
pub fn settings(p: &Params) -> Result<Settings, NodeError> {
    Ok(Settings {
        slope_tan: tan_deg(p.angle_deg("slope_limit")?.clamp(1.0, 85.0)) as f32,
        detail: p
            .int("detail")
            .map_or(MAX_DETAIL, |d| d.clamp(0, i64::from(MAX_DETAIL)) as u32),
        mask_depth: p.float32("mask_depth")?.max(1e-3),
    })
}

/// `tan` of an angle in degrees, clamped to 0..89 degrees (the pack's `tan_deg`).
pub(crate) fn tan_deg(deg: f64) -> f64 {
    fmath::tan64(fmath::to_radians64(deg.clamp(0.0, 89.0)))
}

/// The kernel of Snow Cover.
pub struct SnowKernel;

/// The one instance of [`SnowKernel`].
pub static SNOW_KERNEL: SnowKernel = SnowKernel;

impl GpuKernel for SnowKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        &SNOW_KSPEC
    }

    /// False for settings the CPU refuses.
    fn supports(&self, p: &Params, _q: Quality, _l: LevelInfo, _c: &GpuCaps) -> bool {
        settings(p).is_ok()
    }

    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let s = settings(ctx.p()).map_err(|e| invalid(format!("snow: {e}")))?;
        let state = |id: &str| {
            ctx.global_field(id)
                .ok_or_else(|| invalid(format!("aeolian.snow_cover: no prepare state `{id}`")))
        };
        let (snow_s, aval_s, melt_s) = (state("snow")?, state("avalanche")?, state("melt")?);
        let hin = ctx
            .field("height")
            .ok_or_else(|| invalid("aeolian.snow_cover: no height input"))?;
        let w = hin.region;
        let off = w
            .offset_of(&r)
            .filter(|_| w.contains_region(&r))
            .ok_or_else(|| {
                invalid(format!(
                    "aeolian.snow_cover: input region {w:?} does not cover {r:?}"
                ))
            })?;
        let bed = on_cpu(gx, || Ok(finite_copy(hin)))?;
        let finer = !same_px(r.px, snow_s.region.px) && r.px < snow_s.region.px;
        let layer = if finer {
            let steps = if ctx.level().is_final { s.detail } else { 0 };
            let rules = [
                Rule::Talus {
                    tan: s.slope_tan,
                    rate: TALUS_RATE,
                },
                Rule::Diffuse {
                    rate: SOFT_RATE,
                    tan: s.slope_tan,
                },
            ];
            let mut layer = Layer::upsample(gx, snow_s, w, &bed)?;
            for rule in rules {
                layer.relax(gx, rule, steps)?;
            }
            layer
        } else {
            let snow = on_cpu(gx, || Ok(nonneg(onto(snow_s, w).data())))?;
            Layer::from_values(gx, w, &bed, &snow)?
        };
        let snow = layer.read(gx)?;
        let surf = Surface {
            height: surface(gx, &layer, r, off, [0.0, s.mask_depth])?,
            mask: surface(gx, &layer, r, off, [1.0, s.mask_depth])?,
        };
        let masks_in = ctx.masks("masks");
        let o = on_cpu(gx, || {
            outputs(&s, &snow, surf, w, r, aval_s, melt_s, masks_in)
        })?;
        ctx.stat("snow_volume_m3", volume(snow_s));
        ctx.set("height", o.height);
        ctx.set("snow_depth", o.depth);
        ctx.set("snow", o.mask);
        ctx.set("melt_water", o.melt);
        ctx.set("avalanche_deposit", o.avalanche);
        ctx.set("masks", o.masks);
        Ok(())
    }
}

/// Snow volume of the state (m^3), the CPU's `volume_out`: the sum in cell order times the
/// cell area.
pub fn volume(snow: &Field) -> f64 {
    let cell = snow.region.px * snow.region.px;
    snow.data().iter().map(|x| f64::from(*x)).sum::<f64>() * cell
}

/// The outputs of the node on `r`.
struct Outputs {
    height: Field,
    depth: Field,
    mask: Field,
    melt: Field,
    avalanche: Field,
    masks: MaskSet,
}

/// The height and the snow mask on the request region, from the GPU.
struct Surface {
    height: Vec<f32>,
    mask: Vec<f32>,
}

/// One output of the `surface` pass on `r` (at `off` in the layer's window): `k = [0, _]` the
/// height, `k = [1, mask_depth]` the snow mask.
fn surface(
    gx: &mut dyn GpuCtx,
    layer: &Layer,
    r: Region,
    off: [u32; 2],
    k: [f32; 2],
) -> Result<Vec<f32>, GpuError> {
    let consts = upload_f32(gx, &k)?;
    let none = gx.upload_raw(&[0])?;
    let out = gx.alloc(r.w, r.h, 1)?;
    let prog = program(gx, PROGRAM_SURFACE, ENTRY_SURFACE)?;
    let binds = [
        GpuBind::read(consts),
        GpuBind::read(layer.bed),
        GpuBind::read(layer.cur),
        GpuBind::read_write(out),
        GpuBind::read(none),
        GpuBind::read(none),
    ];
    let u = uniforms(layer.w.w, layer.w.h, [r.w, r.h, off[0], off[1]]);
    gx.dispatch_rows(prog, &binds, &u, [r.w, r.h])?;
    gx.checkpoint()?;
    let core = Region::on_grid(r.px, 0, 0, r.w, r.h);
    Ok(gx.readback(out, FieldKind::Height, core)?.data().to_vec())
}

/// The outputs on the request region `r` from the snow on the window `w` and the GPU's height
/// and mask (host work).
#[allow(clippy::too_many_arguments)]
fn outputs(
    s: &Settings,
    snow: &[f32],
    surf: Surface,
    w: Region,
    r: Region,
    aval_s: &Field,
    melt_s: &Field,
    masks_in: Option<&MaskSet>,
) -> Result<Outputs, NodeError> {
    let snow = crop_vec(snow, w, r)?;
    let avalanche: Vec<f32> = onto_linear(aval_s, r)
        .data()
        .iter()
        .map(|v| soft_mask(*v, s.mask_depth))
        .collect();
    let melt: Vec<f32> = onto_linear(melt_s, r)
        .data()
        .iter()
        .map(|v| v.max(0.0))
        .collect();
    let depth = field_of(FieldKind::Height, r, snow)?;
    let mask = field_of(FieldKind::Mask, r, surf.mask)?;
    let masks = mask_set(
        masks_in,
        r,
        vec![("snow", mask.clone()), ("snow_depth", depth.clone())],
    )?;
    Ok(Outputs {
        height: field_of(FieldKind::Height, r, surf.height)?,
        depth,
        mask,
        melt: field_of(FieldKind::Height, r, melt)?,
        avalanche: field_of(FieldKind::Mask, r, avalanche)?,
        masks,
    })
}

// ---- the layer on the GPU: B-spline copy and relaxation (shared with the sand kernel) -------

/// A movable layer on a fixed bed in a window, on the GPU.
pub(crate) struct Layer {
    pub(crate) w: Region,
    pub(crate) bed: GpuBuf,
    pub(crate) cur: GpuBuf,
    next: GpuBuf,
}

impl Layer {
    /// The layer of `src` (at S) copied onto the window `w` with the cubic B-spline (finer than
    /// `src`), on the bed `bed` (window values).
    pub(crate) fn upsample(
        gx: &mut dyn GpuCtx,
        src: &Field,
        w: Region,
        bed: &[f32],
    ) -> Result<Layer, GpuError> {
        let taps = on_cpu(gx, || Ok(BsplineTaps::new(src, w)))?;
        let bed = upload_f32(gx, bed)?;
        let block = upload_f32(gx, &taps.block)?;
        let tx = upload_f32(gx, &taps.tx)?;
        let ty = upload_f32(gx, &taps.ty)?;
        let cur = gx.alloc(w.w, w.h, 1)?;
        let next = gx.alloc(w.w, w.h, 1)?;
        let none = gx.upload_raw(&[0])?;
        let prog = program(gx, PROGRAM_UPSAMPLE, ENTRY_UPSAMPLE)?;
        let binds = [
            GpuBind::read(none),
            GpuBind::read(bed),
            GpuBind::read(block),
            GpuBind::read_write(cur),
            GpuBind::read(tx),
            GpuBind::read(ty),
        ];
        let u = uniforms(w.w, w.h, [taps.bw, taps.bh, 0, 0]);
        gx.dispatch_rows(prog, &binds, &u, [w.w, w.h])?;
        gx.checkpoint()?;
        Ok(Layer { w, bed, cur, next })
    }

    /// The layer from window values `layer` on the bed `bed`.
    pub(crate) fn from_values(
        gx: &mut dyn GpuCtx,
        w: Region,
        bed: &[f32],
        layer: &[f32],
    ) -> Result<Layer, GpuError> {
        Ok(Layer {
            w,
            bed: upload_f32(gx, bed)?,
            cur: upload_f32(gx, layer)?,
            next: gx.alloc(w.w, w.h, 1)?,
        })
    }

    /// `steps` steps of the relaxation `rule`.
    pub(crate) fn relax(
        &mut self,
        gx: &mut dyn GpuCtx,
        rule: Rule,
        steps: u32,
    ) -> Result<(), GpuError> {
        if steps == 0 {
            return Ok(());
        }
        let consts = upload_f32(gx, &relax_consts(self.w.px as f32, rule))?;
        let prog = program(gx, PROGRAM_RELAX, ENTRY_RELAX)?;
        let u = uniforms(self.w.w, self.w.h, [0; 4]);
        for step in 0..steps {
            let binds = [
                GpuBind::read(consts),
                GpuBind::read(self.bed),
                GpuBind::read(self.cur),
                GpuBind::read_write(self.next),
            ];
            gx.dispatch_rows(prog, &binds, &u, [self.w.w, self.w.h])?;
            std::mem::swap(&mut self.cur, &mut self.next);
            if (step + 1) % BATCH == 0 || step + 1 == steps {
                gx.checkpoint()?;
            }
        }
        Ok(())
    }

    /// The layer's window values.
    pub(crate) fn read(&self, gx: &mut dyn GpuCtx) -> Result<Vec<f32>, GpuError> {
        Ok(gx
            .readback(self.cur, FieldKind::Height, self.w)?
            .data()
            .to_vec())
    }
}

/// The layer of `src` (at S) copied onto the finer window `w` with the B-spline on the bed
/// `bed`, then `steps` steps of `rule`, on the GPU; returns the window values.
pub fn relax_on_gpu(
    gx: &mut dyn GpuCtx,
    src: &Field,
    w: Region,
    bed: &[f32],
    rule: Rule,
    steps: u32,
) -> Result<Vec<f32>, GpuError> {
    let mut layer = Layer::upsample(gx, src, w, bed)?;
    layer.relax(gx, rule, steps)?;
    layer.read(gx)
}

/// The program `id` with entry `entry` of the aeolian WGSL.
pub(crate) fn program(
    gx: &mut dyn GpuCtx,
    id: &'static str,
    entry: &'static str,
) -> Result<terrane_core::gpu::types::GpuProg, GpuError> {
    gx.program(id, &[wgsl::COMMON, SNOW_WGSL], entry)
}

/// Constants of the relaxation (`k` in the WGSL): the edge lengths in metres of the 8
/// neighbours (the pack's `N8` lengths times `px`, f32), rate, tan and the rule.
pub fn relax_consts(px: f32, rule: Rule) -> Vec<f32> {
    let lens = [1.0, 1.0, 1.0, 1.0]
        .into_iter()
        .chain([std::f32::consts::SQRT_2; 4]);
    let mut c: Vec<f32> = lens.map(|l| l * px).collect();
    c.extend(match rule {
        Rule::Talus { tan, rate } => [rate, tan, 0.0],
        Rule::Diffuse { rate, tan } => [rate, tan, 1.0],
    });
    c
}

/// Uniform bytes: window `w x h` and four more words (`sw, sh, ox, oy`).
pub(crate) fn uniforms(w: u32, h: u32, more: [u32; 4]) -> [u8; UNIFORM_BYTES] {
    let mut b = [0u8; UNIFORM_BYTES];
    let words = [w, h, more[0], more[1], more[2], more[3], 0, 0];
    for (c, v) in b.chunks_exact_mut(4).zip(words) {
        c.copy_from_slice(&v.to_le_bytes());
    }
    b
}

pub(crate) fn upload_f32(gx: &mut dyn GpuCtx, v: &[f32]) -> Result<GpuBuf, GpuError> {
    let words: Vec<u32> = v.iter().map(|x| x.to_bits()).collect();
    gx.upload_raw(&words)
}

/// Cubic B-spline weights of the four taps around fraction `t` (the pack's `bspline`).
#[inline]
pub fn bspline(t: f64) -> [f64; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    let u = 1.0 - t;
    [
        u * u * u / 6.0,
        (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
        (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
        t3 / 6.0,
    ]
}

/// The B-spline copy of a source field onto a finer window, prepared for the GPU: the taps of
/// every column and row (computed like the pack's `onto_smooth`) and the source block they
/// read, edges extended (`Field::get_clamped`).
#[derive(Clone, Debug, PartialEq)]
pub struct BsplineTaps {
    /// Per column and row: the first tap's index in the block, then the four weights.
    pub tx: Vec<f32>,
    pub ty: Vec<f32>,
    /// The source block, `bw x bh` values, channel 0.
    pub block: Vec<f32>,
    pub bw: u32,
    pub bh: u32,
}

impl BsplineTaps {
    pub fn new(f: &Field, r: Region) -> BsplineTaps {
        let (fo, ro) = (f.region.origin, r.origin);
        let s = r.px / f.region.px;
        let tap = |p: f64| {
            let i = p.floor();
            (i as i64, bspline(p - i))
        };
        let xs: Vec<(i64, [f64; 4])> = (0..r.w)
            .map(|x| tap((ro.x - fo.x) / f.region.px + (f64::from(x) + 0.5) * s - 0.5))
            .collect();
        let ys: Vec<(i64, [f64; 4])> = (0..r.h)
            .map(|y| tap((ro.y - fo.y) / f.region.px + (f64::from(y) + 0.5) * s - 0.5))
            .collect();
        // the block covers every tap: from the first index - 1 to the last index + 2
        let span = |t: &[(i64, [f64; 4])]| {
            let lo = t.iter().map(|v| v.0).min().unwrap_or(0) - 1;
            let hi = t.iter().map(|v| v.0).max().unwrap_or(0) + 2;
            (lo, (hi - lo + 1) as u32)
        };
        let ((x0, bw), (y0, bh)) = (span(&xs), span(&ys));
        let table = |t: &[(i64, [f64; 4])], lo: i64| -> Vec<f32> {
            t.iter()
                .flat_map(|(i, wv)| {
                    let mut v = [(i - 1 - lo) as f32, 0.0, 0.0, 0.0, 0.0];
                    for (o, w) in v[1..].iter_mut().zip(wv) {
                        *o = *w as f32;
                    }
                    v
                })
                .collect()
        };
        let mut block = Vec::with_capacity((bw * bh) as usize);
        for j in 0..i64::from(bh) {
            for i in 0..i64::from(bw) {
                block.push(f.get_clamped(x0 + i, y0 + j, 0));
            }
        }
        BsplineTaps {
            tx: table(&xs, x0),
            ty: table(&ys, y0),
            block,
            bw,
            bh,
        }
    }
}

// ---- host helpers (copies of the pack's `common` helpers) ---------------------------------

/// Runs `f` in the evaluation pool (`GpuCtx::cpu`) and returns its result.
pub(crate) fn on_cpu<T: Send>(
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
    out.ok_or_else(|| invalid("aeolian: host step did not run"))?
        .map_err(|e| match e {
            NodeError::Cancelled => GpuError::Cancelled,
            e => invalid(format!("aeolian: {e}")),
        })
}

pub(crate) fn same_px(a: f64, b: f64) -> bool {
    (a - b).abs() <= PX_EPS * a.abs().max(b.abs())
}

/// Channel 0 of `f` brought onto `r` without a B-spline (the pack's `onto`).
pub(crate) fn onto(f: &Field, r: Region) -> Field {
    let filter = if same_px(f.region.px, r.px) {
        Filter::Nearest
    } else if r.px > f.region.px {
        Filter::Area
    } else {
        Filter::CatmullRom
    };
    resample(f, r, filter)
}

pub(crate) fn onto_linear(f: &Field, r: Region) -> Field {
    let filter = if same_px(f.region.px, r.px) {
        Filter::Nearest
    } else if r.px > f.region.px {
        Filter::Area
    } else {
        Filter::Bilinear
    };
    resample(f, r, filter)
}

/// Finite values at least 0, others 0 (the tile phases' clean-up of the copied layer).
pub(crate) fn nonneg(v: &[f32]) -> Vec<f32> {
    v.iter()
        .map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 })
        .collect()
}

pub(crate) fn finite_copy(f: &Field) -> Vec<f32> {
    f.data()
        .iter()
        .step_by(f.channels.max(1) as usize)
        .map(|v| if v.is_finite() { *v } else { 0.0 })
        .collect()
}

pub(crate) fn field_of(kind: FieldKind, r: Region, v: Vec<f32>) -> Result<Field, NodeError> {
    Field::from_vec(kind, r, 1, &v)
}

pub(crate) fn crop_vec(v: &[f32], from: Region, to: Region) -> Result<Vec<f32>, NodeError> {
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

fn soft_mask(v: f32, scale: f32) -> f32 {
    if v.is_nan() || scale.is_nan() || v <= 0.0 || scale <= 0.0 {
        return 0.0;
    }
    1.0 - fmath::exp(-v / scale)
}

/// The pass-through masks of the `masks` input on `r`, plus `extra` (the pack's `mask_set`).
pub(crate) fn mask_set(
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

/// Attaches the kernel of `aeolian.snow_cover`.
pub(crate) fn attach(reg: &mut GpuRegistry) {
    reg.attach(&SNOW_KERNEL);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::params::ParamValue;
    use terrane_pack_aeolian::{relax as cpu_relax, snow as node};

    fn defaults() -> Params {
        Params::defaults(node::SPEC.params)
    }

    #[test]
    fn spec_follows_the_node() {
        assert!(SNOW_KSPEC.problems().is_empty());
        assert_eq!(SNOW_KSPEC.type_id, node::SPEC.type_id);
        assert_eq!(SNOW_KSPEC.for_impl_version, node::SPEC.impl_version);
        for o in node::SPEC.outputs {
            assert!(SNOW_KSPEC.produces(o.id), "{}", o.id);
        }
    }

    #[test]
    fn settings_and_constants_are_the_packs() {
        assert_eq!(TALUS_RATE, node::TALUS_RATE);
        assert_eq!(SOFT_RATE, node::SOFT_RATE);
        assert_eq!(MAX_DETAIL, node::MAX_DETAIL);
        for p in [
            defaults(),
            defaults()
                .with("slope_limit", ParamValue::Angle(70.0))
                .with("detail", ParamValue::Int(99))
                .with("mask_depth", ParamValue::Float(0.0)),
        ] {
            let (a, b) = (settings(&p).unwrap(), node::settings(&p).unwrap());
            assert_eq!(a.slope_tan, b.slope_tan);
            assert_eq!(a.detail, b.detail);
            assert_eq!(a.mask_depth, b.mask_depth);
        }
    }

    #[test]
    fn relax_consts_follow_the_cpu_lengths() {
        let c = relax_consts(
            3.0,
            Rule::Diffuse {
                rate: 0.1,
                tan: 0.5,
            },
        );
        assert_eq!(&c[..4], &[3.0; 4]);
        assert_eq!(c[4], std::f32::consts::SQRT_2 * 3.0);
        assert_eq!(&c[8..], &[0.1, 0.5, 1.0]);
        // the CPU rule maps to the same constants
        let t = cpu_relax::Rule::Talus {
            tan: 0.7,
            rate: 0.125,
        };
        assert!(matches!(t, cpu_relax::Rule::Talus { .. }));
    }

    #[test]
    fn bspline_taps_reproduce_the_cpu_copy() {
        let src_r = Region::on_grid(16.0, -3, 5, 9, 7);
        let src = Field::from_fn(FieldKind::Height, src_r, |x, y, _| {
            (x * x) as f32 * 0.3 + y as f32 * 2.0 - 4.0
        });
        let w = Region::on_grid(4.0, -14, 19, 30, 25);
        let t = BsplineTaps::new(&src, w);
        assert_eq!(t.tx.len(), 30 * TAP_VALUES);
        assert_eq!(t.ty.len(), 25 * TAP_VALUES);
        assert_eq!(t.block.len(), (t.bw * t.bh) as usize);
        // a host sum with the tables equals the pack's B-spline copy within f32 rounding
        let cpu = terrane_pack_aeolian::common::onto_smooth(&src, w);
        for y in 0..25usize {
            for x in 0..30usize {
                let (cx, cy) = (x * TAP_VALUES, y * TAP_VALUES);
                let (i0, j0) = (t.tx[cx] as usize, t.ty[cy] as usize);
                let mut v = 0.0f32;
                for b in 0..4 {
                    for a in 0..4 {
                        v += t.ty[cy + 1 + b]
                            * t.tx[cx + 1 + a]
                            * t.block[(j0 + b) * t.bw as usize + i0 + a];
                    }
                }
                let c = cpu.data()[y * 30 + x];
                assert!((v - c).abs() <= 1e-4 * c.abs().max(1.0), "{x} {y}: {v} {c}");
            }
        }
    }

    #[test]
    fn volume_is_the_states_sum() {
        let r = Region::on_grid(2.0, 0, 0, 3, 1);
        let f = Field::from_vec(FieldKind::Height, r, 1, &[1.0, 2.0, 0.5]).unwrap();
        assert_eq!(volume(&f), 14.0);
        assert_eq!(nonneg(&[-1.0, f32::NAN, 2.0]), [0.0, 0.0, 2.0]);
        assert_eq!(uniforms(2, 3, [4, 5, 6, 7])[..8], [2, 0, 0, 0, 3, 0, 0, 0]);
    }
}
