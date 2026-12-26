//! GPU kernel of `datamaps.occlusion` (pack datamaps N16, plan 2.6 and 2.10): the horizon scan.
//! Owner GP5.
//!
//! The first far-field kernel. The WGSL (`shaders/horizon.wgsl`) is the horizon scan of
//! `terrane_light::horizon` (L1) step for step; the CPU path stays the reference:
//!
//! - **Same tables.** The step pattern, the direction vectors of the 16 interleaved rotations
//!   (4 x 4 block), the nearest far direction of each near one, the coarse level of each step
//!   level and the blur taps are built by the public functions of `terrane_light::horizon` and
//!   uploaded as words (`upload_raw`), so the GPU marches the same points in the same
//!   directions.
//! - **Same pyramids.** The fine max pyramid (tile plus the halo of at most 256 px) is built on
//!   the host with `terrane_light::pyramid::MaxPyramid` in the evaluation pool (`GpuCtx::cpu`)
//!   and uploaded level by level; the coarse far field (`ctx.coarse("height")`, brought onto a
//!   whole multiple of the pixel size like the node does) and its pyramid
//!   (`terrane_light::horizon::CoarseHeights`) the same way. Steps inside the full-resolution
//!   radius read the fine field, farther steps the coarse field, by the CPU's rules (fully
//!   covered cells only, bilinear on level 0, cell maximum above).
//! - **Same order.** Far directions first, then each near direction combined with its nearest
//!   far direction and added to the running sum of `1 / (1 + s^2)` in the CPU's order; then
//!   the 5 x 5 depth-aware blur and the depth-aware bilinear upsampling (half resolution below
//!   `Quality::Final`), then the clamp. Contrast (`visibility ^ contrast`) is applied on the
//!   host with `fmath::powf`, bit-equal to the node.
//! - **Sliced dispatch** (plan 2.10). The sample grid is cut into bands of rows (at most
//!   [`BAND_SAMPLES`] samples, so the per-band buffers stay small), every band is dispatched
//!   **by azimuth** (one dispatch per far direction, one per near direction) and the runtime
//!   cuts every dispatch into row strips with a checkpoint between them. Each sample's value
//!   depends only on its world position, so bands do not change the result.
//!
//! Integer world pixel and cell indices run in i32 on the GPU; a job whose indices leave
//! `+-2^30` (far beyond a 256K grid) returns `Unsupported` and the node falls back to the CPU
//! with one notice. Heights go up as f32 bits; "no surface" cells (non-finite input) are tested
//! on their exponent bits and never enter arithmetic, like the CPU treats `-inf`.
//!
//! # Tolerance (plan 2.10: horizon scan 2/255)
//!
//! [`HORIZON_TOL`]: 2/255 at most, no outliers, against the CPU at the same context
//! resolution. The results are not bit-equal: a GPU may fuse a multiply and an add (bilinear
//! heights, the slope), WGSL's division and square root are not required to round like the
//! CPU's, and the coarse bilinear position is computed in i32 plus an f32 fraction where the CPU
//! uses f64. Measured differences on lavapipe are in the handoff note
//! (`docs/dev/handoff/GP5.md`); the difference to the full-resolution CPU result (context =
//! request) is reported by `tests/horizon_parity.rs`, not gated.
//!
//! # What runs on the CPU instead
//!
//! - Settings the CPU refuses ([`OcclusionKernel::supports`] is false).
//! - Jobs whose buffers do not fit the adapter (`Unsupported`, one notice): the fine pyramid
//!   and the coarse pyramid each go in one buffer (a 4096 px context field is about 90 MiB).
//! - The viewport's AO light map stays on the CPU (plan 2.6; not this node).
//!
//! # Speed (estimates)
//!
//! lavapipe on the shared 4-core machine runs the shader on the same CPU cores; the figures in
//! the handoff note say nothing about GPU speed. Plan 2.10 expects 20-60x over the CPU on a
//! discrete GPU (estimate, not measured). The static cost rule sends jobs of at least
//! 512 x 512 px ([`MIN_PX_HORIZON`]) to the GPU: the CPU scan costs about 6 us per pixel.

use crate::invalid;
use std::borrow::Cow;
use terrane_core::ctx::{EvalCtx, LevelInfo, Quality};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    GpuBind, GpuBuf, GpuCaps, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuOutput, GpuTol,
    MIN_PX_SOURCE, TolScale,
};
use terrane_core::gpu::wgsl;
use terrane_core::ops::{fmath, resample};
use terrane_core::params::Params;
use terrane_core::region::Region;
use terrane_light::horizon::{
    BLUR_RADIUS, BLUR_TAPS, BUILD_HALO_PX, CoarseHeights, DEPTH_SIGMA_SAMPLES, FAR_DIRS,
    HorizonParams, NEAR_RADIUS_PX, STEPS, coarse_factor, coarse_levels, direction_tables,
    steps_upto,
};
use terrane_light::pyramid::MaxPyramid;

/// The WGSL of the kernel (joined after `COMMON`).
pub const HORIZON_WGSL: &str = include_str!("../shaders/horizon.wgsl");
/// Entry of the far-direction pass.
pub const ENTRY_FAR: &str = "far_scan";
/// Entry of the near-direction pass.
pub const ENTRY_NEAR: &str = "near_scan";
/// Entry of the blur pass.
pub const ENTRY_BLUR: &str = "blur_band";
/// Entry of the upsampling pass.
pub const ENTRY_UPSAMPLE: &str = "upsample";
/// Program ids (name the cached pipelines).
pub const PROGRAM_FAR: &str = "datamaps.occlusion.far";
pub const PROGRAM_NEAR: &str = "datamaps.occlusion.near";
pub const PROGRAM_BLUR: &str = "datamaps.occlusion.blur";
pub const PROGRAM_UPSAMPLE: &str = "datamaps.occlusion.upsample";
/// Words of the uniform block (`HorizonUniforms` in the WGSL).
pub const UNIFORM_WORDS: usize = 28;
/// Bytes of the uniform block.
pub const UNIFORM_BYTES: usize = UNIFORM_WORDS * 4;
/// Words of one pyramid level header in the table (`LEVEL_WORDS` in the WGSL).
pub const LEVEL_WORDS: usize = 9;
/// Channels of a raw and of a blurred sample: visibility, validity, height (`RAW_CH`).
pub const RAW_CH: u8 = 3;
/// Largest number of raw samples in one band: the far-slope buffer of a band is then at most
/// 32 MiB (8 f32 per sample), far below the portable binding limit of 128 MiB.
pub const BAND_SAMPLES: u64 = 1 << 20;
/// World pixel and cell indices must stay inside `+-COORD_LIMIT` (i32 on the GPU, with room for
/// the 65,536 px of the longest step).
pub const COORD_LIMIT: i64 = 1 << 30;
/// Side length of the static cost rule: the CPU scan costs about 6 us per pixel (N16), so
/// smaller jobs than a filter's already pay off.
pub const MIN_PX_HORIZON: u32 = MIN_PX_SOURCE;
/// The kernel's estimate of scratch layers (raw, blurred and far-slope bands, the fine
/// pyramid); the coarse pyramid does not scale with the job.
pub const SCRATCH_LAYERS: u8 = 4;
/// Number of entries of the coarse-level table (`coarse_levels` covers step levels 0..16).
const COARSE_LEVEL_WORDS: usize = 16;

/// Tolerance of plan 2.10 for the horizon scan: 2/255 of the 0..1 scale, no outliers.
pub const HORIZON_TOL: GpuTol = GpuTol {
    max_abs: 2.0 / 255.0,
    rms: 2.0 / 255.0,
    outlier_fraction: 0.0,
};

static OUTPUTS: &[GpuOutput] = &[GpuOutput {
    id: "mask",
    scale: TolScale::One,
    tol: HORIZON_TOL,
}];

/// The kernel spec of `datamaps.occlusion`: impl_version 1 of the node, kernel version 1.
pub static OCCLUSION_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: OUTPUTS,
    min_px: MIN_PX_HORIZON,
    scratch_layers: SCRATCH_LAYERS,
    ..GpuKernelSpec::new("datamaps.occlusion", 1, 1)
};

/// The settings of one Occlusion evaluation, read like the node
/// (`terrane_pack_datamaps::occlusion::Settings`; a test checks both agree).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub radius_m: f64,
    pub more_directions: bool,
    pub contrast: f32,
}

impl Settings {
    /// Reads the node's params (`radius`, `more_directions`, `contrast`).
    pub fn read(p: &Params) -> Result<Self, NodeError> {
        Ok(Settings {
            radius_m: p.float("radius")?,
            more_directions: p.bool("more_directions")?,
            contrast: p.float32("contrast")?,
        })
    }

    /// The node's halo in pixels at pixel size `px` (the node's rule).
    pub fn halo_px(&self, px: f64) -> u32 {
        if !(px > 0.0 && px.is_finite() && self.radius_m > 0.0) {
            return 0;
        }
        let mut hp = HorizonParams::for_quality(Quality::Draft, self.radius_m);
        hp.fine_radius_px = (self.radius_m / px).ceil().min(1.0e6) as u32;
        hp.halo_px().min(BUILD_HALO_PX)
    }

    /// The scan settings for a quality and a halo (the node's rule).
    pub fn horizon(&self, q: Quality, halo_px: u32) -> HorizonParams {
        let hp = HorizonParams::for_quality(q, self.radius_m);
        let hp = if self.more_directions { hp.high() } else { hp };
        hp.with_halo(halo_px)
    }

    /// `visibility ^ contrast` of one scanned value, clamped to 0..1 (NaN to 0), as the node.
    pub fn shade(&self, v: f32) -> f32 {
        let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        if self.contrast == 1.0 {
            v
        } else {
            fmath::powf(v, self.contrast)
        }
    }
}

/// The coarse context field on a lattice whose pixel size is a whole multiple of `fine_px`, the
/// node's rule (`terrane_pack_datamaps::common::coarse_on_lattice`; a test checks both agree):
/// the field itself when it already is, else channel 0 resampled (smooth) onto the next
/// coarser whole multiple.
pub fn coarse_on_lattice(coarse: &Field, fine_px: f64) -> Result<Cow<'_, Field>, NodeError> {
    let cp = coarse.region.px;
    if !(fine_px > 0.0 && cp > 0.0 && fine_px.is_finite() && cp.is_finite()) {
        return Err(NodeError::Contract("coarse field: bad pixel size".into()));
    }
    let ratio = cp / fine_px;
    let f = ratio.round();
    if f >= 1.0 && (ratio - f).abs() < LATTICE_TOL * f {
        return Ok(Cow::Borrowed(coarse));
    }
    let k = (ratio - LATTICE_TOL).ceil().max(1.0);
    let npx = fine_px * k;
    let rect = coarse.region.rect();
    let x0 = (rect.min.x / npx).floor() as i64;
    let y0 = (rect.min.y / npx).floor() as i64;
    let x1 = (rect.max.x / npx).ceil() as i64;
    let y1 = (rect.max.y / npx).ceil() as i64;
    let w = (x1 - x0).max(1) as u32;
    let h = (y1 - y0).max(1) as u32;
    let dst = Region::on_grid(npx, x0, y0, w, h);
    Ok(Cow::Owned(resample::resample_smooth(
        &channel0(coarse),
        dst,
    )))
}

/// Relative tolerance of "a whole multiple" in [`coarse_on_lattice`] (the node's 1e-9).
const LATTICE_TOL: f64 = 1e-9;

/// Channel 0 of a field (the field itself when it has one channel), as the node's `channel0`.
pub(crate) fn channel0(f: &Field) -> Cow<'_, Field> {
    if f.channels == 1 {
        return Cow::Borrowed(f);
    }
    let c = usize::from(f.channels.max(1));
    let mut o = Field::new(FieldKind::Scalar, f.region).with_unit(f.unit);
    for (d, s) in o.data_mut().iter_mut().zip(f.data().chunks_exact(c)) {
        *d = s[0];
    }
    Cow::Owned(o)
}

/// The step ranges of a scan (`terrane_light`'s scanner): near steps `0..near_end`, far steps
/// `far_start..far_end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepRanges {
    pub near_end: u32,
    pub far_start: u32,
    pub far_end: u32,
}

impl StepRanges {
    /// The ranges for a radius of `radius_m` metres on pixels of `px` metres.
    pub fn new(radius_m: f64, px: f64) -> Self {
        let radius_px = (radius_m / px) as f32;
        let near_end = steps_upto(radius_px.min(NEAR_RADIUS_PX));
        let far_start = near_end.max(steps_upto(NEAR_RADIUS_PX));
        let far_end = steps_upto(radius_px).max(far_start);
        StepRanges {
            near_end: near_end as u32,
            far_start: far_start as u32,
            far_end: far_end as u32,
        }
    }

    /// The largest pyramid level a step of the scan reads.
    fn max_level(&self) -> usize {
        STEPS[..self.far_end.max(self.near_end) as usize]
            .iter()
            .map(|s| usize::from(s.level))
            .max()
            .unwrap_or(0)
    }
}

/// `v` as an i32 word if it lies inside `+-COORD_LIMIT` (also used by GP8's kernels).
pub(crate) fn coord(v: i64) -> Result<u32, GpuError> {
    if v.abs() >= COORD_LIMIT {
        return Err(GpuError::Unsupported);
    }
    Ok(v as i32 as u32)
}

/// Pyramid levels as words: the level headers (offset, origin, size, fully covered cells; see
/// `Level` in the WGSL) and the f32 bits of the values, level after level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LevelWords {
    pub headers: Vec<u32>,
    pub data: Vec<u32>,
}

impl LevelWords {
    /// The first `count` levels of `p` (all if fewer). The fully covered cell ranges follow
    /// `MaxPyramid::full_cell`.
    pub fn new(p: &MaxPyramid, count: usize) -> Result<Self, GpuError> {
        let base = p.base();
        let [bx, by] = base.world_px();
        let (bw, bh) = (i64::from(base.w), i64::from(base.h));
        let mut out = LevelWords::default();
        for l in 0..count.min(p.len()) {
            let f = p
                .level(l)
                .ok_or_else(|| invalid("horizon: missing level"))?;
            let s = 1i64 << l;
            let [x0, y0] = f.region.world_px();
            let offset = u32::try_from(out.data.len()).map_err(|_| GpuError::Unsupported)?;
            out.headers.extend([
                offset,
                coord(x0)?,
                coord(y0)?,
                f.region.w,
                f.region.h,
                coord(-((-bx).div_euclid(s)))?,
                coord((bx + bw).div_euclid(s) - 1)?,
                coord(-((-by).div_euclid(s)))?,
                coord((by + bh).div_euclid(s) - 1)?,
            ]);
            out.data.extend(f.data().iter().map(|v| v.to_bits()));
        }
        Ok(out)
    }

    /// Number of levels.
    pub fn levels(&self) -> usize {
        self.headers.len() / LEVEL_WORDS
    }
}

/// Word offsets of the parts of the table (`off_*` in the uniform block).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableOffsets {
    pub steps: u32,
    pub coarse_level: u32,
    pub near: u32,
    pub far: u32,
    pub n2f: u32,
    pub fine_hdr: u32,
    pub coarse_hdr: u32,
    pub taps: u32,
}

/// The table buffer: steps (distance bits, level), the coarse level of each step level (-1 for
/// bilinear), near and far directions of the 16 rotations (f32 bits), the nearest far direction
/// of each near one, the fine and the coarse level headers, the blur taps.
pub fn table(
    near_n: usize,
    factor: Option<i64>,
    fine: &LevelWords,
    coarse: &LevelWords,
) -> (Vec<u32>, TableOffsets) {
    let mut t = Vec::new();
    let mut off = TableOffsets::default();
    let mark = |t: &Vec<u32>| t.len() as u32;
    off.steps = mark(&t);
    for s in &STEPS {
        t.extend([s.dist_px.to_bits(), u32::from(s.level)]);
    }
    off.coarse_level = mark(&t);
    let levels = coarse_levels(factor);
    t.extend(
        levels
            .iter()
            .take(COARSE_LEVEL_WORDS)
            .map(|m| m.map_or(-1i32, |m| m as i32) as u32),
    );
    let (near, far, n2f) = direction_tables(near_n);
    off.near = mark(&t);
    for d in near.iter().flatten() {
        t.extend([d[0].to_bits(), d[1].to_bits()]);
    }
    off.far = mark(&t);
    for d in far.iter().flatten() {
        t.extend([d[0].to_bits(), d[1].to_bits()]);
    }
    off.n2f = mark(&t);
    t.extend(n2f.iter().flatten().map(|j| u32::from(*j)));
    off.fine_hdr = mark(&t);
    t.extend_from_slice(&fine.headers);
    off.coarse_hdr = mark(&t);
    t.extend_from_slice(&coarse.headers);
    off.taps = mark(&t);
    t.extend(BLUR_TAPS.iter().map(|w| w.to_bits()));
    (t, off)
}

/// The sample grid of a scan in world sample indices (`terrane_light`'s `SampleGrid`): sample
/// `(gx, gy)` sits on world pixel `(gx * stride, gy * stride)`; columns `min_x ..= max_x` and
/// rows `min_y ..= max_y` cover the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleGrid {
    pub stride: i64,
    pub min_x: i64,
    pub max_x: i64,
    /// Extra sample row and column read by the upsampling (1 at half resolution).
    pub up: i64,
}

impl SampleGrid {
    pub fn new(out: Region, stride: u32) -> Self {
        let s = i64::from(stride.max(1));
        let [ox, _] = out.world_px();
        let up = i64::from(s > 1);
        SampleGrid {
            stride: s,
            min_x: ox.div_euclid(s),
            max_x: (ox + i64::from(out.w) - 1).div_euclid(s) + up,
            up,
        }
    }

    /// Raw samples per row: the blurred columns plus the blur margin on both sides.
    pub fn raw_w(&self) -> i64 {
        self.max_x - self.min_x + 1 + 2 * BLUR_RADIUS
    }

    /// The band of output rows `rows` (world rows): its raw sample rows.
    pub fn band(&self, out: Region, rows: std::ops::Range<u32>) -> Band {
        let [_, oy] = out.world_px();
        let first = (oy + i64::from(rows.start)).div_euclid(self.stride);
        let last = (oy + i64::from(rows.end) - 1).div_euclid(self.stride) + self.up;
        Band {
            out_rows: rows,
            raw_gy0: first - BLUR_RADIUS,
            raw_h: last - first + 1 + 2 * BLUR_RADIUS,
        }
    }

    /// Output rows per band so that a band holds at most [`BAND_SAMPLES`] raw samples (at least
    /// one sample row).
    pub fn rows_per_band(&self) -> u32 {
        let fixed = 2 * BLUR_RADIUS + 1 + self.up;
        let rows = (BAND_SAMPLES as i64 / self.raw_w().max(1) - fixed).max(1) * self.stride;
        rows.clamp(1, i64::from(u32::MAX)) as u32
    }

    /// The bands of the output rows.
    pub fn bands(&self, out: Region) -> Vec<Band> {
        let step = self.rows_per_band();
        (0..out.h)
            .step_by(step as usize)
            .map(|a| self.band(out, a..(a.saturating_add(step)).min(out.h)))
            .collect()
    }
}

/// One band of the scan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Band {
    /// Output rows (relative to the output region).
    pub out_rows: std::ops::Range<u32>,
    /// World sample row of the first raw row.
    pub raw_gy0: i64,
    /// Raw sample rows.
    pub raw_h: i64,
}

/// The uniform block of one dispatch (`HorizonUniforms` in the WGSL, word for word).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Uniforms {
    pub stride: i32,
    pub band_gx0: i32,
    pub band_gy0: i32,
    pub raw_w: u32,
    pub raw_h: u32,
    pub dir: u32,
    pub near_n: u32,
    pub steps: StepWords,
    pub fine_radius: f32,
    pub px_m: f32,
    pub coarse_factor: i32,
    pub n_fine: u32,
    pub n_coarse: u32,
    pub sigma: f32,
    pub out_x0: i32,
    pub out_y0: i32,
    pub out_w: u32,
    pub out_row0: u32,
    pub off: TableOffsets,
}

/// The step ranges as uniform words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StepWords {
    pub far_start: u32,
    pub far_end: u32,
    pub near_end: u32,
}

impl Uniforms {
    /// The bytes of the block, little-endian words in the WGSL's order.
    pub fn bytes(&self) -> [u8; UNIFORM_BYTES] {
        let o = &self.off;
        let words: [u32; UNIFORM_WORDS] = [
            self.stride as u32,
            self.band_gx0 as u32,
            self.band_gy0 as u32,
            self.raw_w,
            self.raw_h,
            self.dir,
            self.near_n,
            self.steps.far_start,
            self.steps.far_end,
            self.steps.near_end,
            self.fine_radius.to_bits(),
            self.px_m.to_bits(),
            self.coarse_factor as u32,
            self.n_fine,
            self.n_coarse,
            self.sigma.to_bits(),
            self.out_x0 as u32,
            self.out_y0 as u32,
            self.out_w,
            self.out_row0,
            o.steps,
            o.coarse_level,
            o.near,
            o.far,
            o.n2f,
            o.fine_hdr,
            o.coarse_hdr,
            o.taps,
        ];
        let mut b = [0u8; UNIFORM_BYTES];
        for (c, w) in b.chunks_exact_mut(4).zip(words) {
            c.copy_from_slice(&w.to_le_bytes());
        }
        b
    }
}

/// Everything the host prepares before the dispatches (also used by GP8's light bake).
pub(crate) struct Prepared {
    pub(crate) table: Vec<u32>,
    pub(crate) fine: LevelWords,
    pub(crate) coarse: LevelWords,
    pub(crate) base: Uniforms,
}

/// Builds the fine pyramid, the level words and the table (host work, in the evaluation pool).
pub(crate) fn prepare(
    height: &Field,
    out: Region,
    coarse: Option<&CoarseHeights>,
    hp: &HorizonParams,
) -> Result<Prepared, GpuError> {
    let px = height.region.px;
    let factor = coarse_factor(coarse, px).map_err(invalid)?.map(|(_, f)| f);
    let ranges = StepRanges::new(hp.radius_m, px);
    let fine_pyr =
        MaxPyramid::build_levels(height, 0, u32::from(hp.fine_level())).map_err(invalid)?;
    let fine = LevelWords::new(&fine_pyr, fine_pyr.len())?;
    let coarse_words = match (coarse, factor) {
        (Some(c), Some(f)) => {
            let used = coarse_levels(Some(f))[..=ranges.max_level()]
                .iter()
                .flatten()
                .max()
                .copied()
                .unwrap_or(0);
            // the coarse level origins are cells of `f` fine pixels and more
            let [cx, cy] = c.heights().region.world_px();
            coord(cx.saturating_mul(f))?;
            coord(cy.saturating_mul(f))?;
            coord((cx + i64::from(c.heights().region.w)).saturating_mul(f))?;
            coord((cy + i64::from(c.heights().region.h)).saturating_mul(f))?;
            LevelWords::new(c.pyramid(), used + 1)?
        }
        _ => LevelWords::default(),
    };
    let near_n = hp.near_dirs as usize;
    let (table, off) = table(near_n, factor, &fine, &coarse_words);
    let [ox, oy] = out.world_px();
    let grid = SampleGrid::new(out, hp.stride());
    coord(ox)?;
    coord(oy)?;
    coord((grid.min_x - BLUR_RADIUS) * grid.stride)?;
    let base = Uniforms {
        stride: grid.stride as i32,
        band_gx0: (grid.min_x - BLUR_RADIUS) as i32,
        raw_w: u32::try_from(grid.raw_w()).map_err(|_| GpuError::Unsupported)?,
        near_n: hp.near_dirs,
        steps: StepWords {
            far_start: ranges.far_start,
            far_end: ranges.far_end,
            near_end: ranges.near_end,
        },
        fine_radius: hp.fine_radius_px as f32,
        px_m: px as f32,
        coarse_factor: factor.map_or(Ok(0), |f| {
            i32::try_from(f).map_err(|_| GpuError::Unsupported)
        })?,
        n_fine: fine.levels() as u32,
        n_coarse: coarse_words.levels() as u32,
        sigma: (DEPTH_SIGMA_SAMPLES * px * f64::from(hp.stride())) as f32,
        out_x0: ox as i32,
        out_w: out.w,
        off,
        ..Uniforms::default()
    };
    Ok(Prepared {
        table,
        fine,
        coarse: coarse_words,
        base,
    })
}

/// The buffers of one scan.
struct Buffers {
    binds: [GpuBind; 7],
    out: GpuBuf,
}

/// Uploads the tables and pyramids and allocates the band buffers and the output.
fn buffers(
    gx: &mut dyn GpuCtx,
    pre: &Prepared,
    out: Region,
    max_raw_h: u32,
) -> Result<Buffers, GpuError> {
    let raw_w = pre.base.raw_w;
    let raw_n = u64::from(raw_w) * u64::from(max_raw_h);
    let sizes = [
        pre.table.len() as u64,
        pre.fine.data.len() as u64,
        pre.coarse.data.len() as u64,
        raw_n * FAR_DIRS as u64,
        u64::from(out.w) * u64::from(out.h),
    ];
    if sizes.iter().any(|n| !gx.caps().fits_buffer(n * 4)) {
        return Err(GpuError::Unsupported);
    }
    let tab = gx.upload_raw(&pre.table)?;
    let fine = gx.upload_raw(&pre.fine.data)?;
    // a buffer is never empty: one unused word without a coarse field
    let coarse = if pre.coarse.data.is_empty() {
        gx.upload_raw(&[0])?
    } else {
        gx.upload_raw(&pre.coarse.data)?
    };
    let far = gx.alloc(raw_w, max_raw_h, FAR_DIRS as u8)?;
    let raw = gx.alloc(raw_w, max_raw_h, RAW_CH)?;
    let blurred = gx.alloc(raw_w, max_raw_h, RAW_CH)?;
    let out_buf = gx.alloc(out.w, out.h, 1)?;
    Ok(Buffers {
        binds: [
            GpuBind::read(tab),
            GpuBind::read(fine),
            GpuBind::read(coarse),
            GpuBind::read_write(far),
            GpuBind::read_write(raw),
            GpuBind::read_write(blurred),
            GpuBind::read_write(out_buf),
        ],
        out: out_buf,
    })
}

/// The four programs of the scan.
struct Programs {
    far: terrane_core::gpu::types::GpuProg,
    near: terrane_core::gpu::types::GpuProg,
    blur: terrane_core::gpu::types::GpuProg,
    upsample: terrane_core::gpu::types::GpuProg,
}

impl Programs {
    fn new(gx: &mut dyn GpuCtx) -> Result<Self, GpuError> {
        let src = [wgsl::COMMON, HORIZON_WGSL];
        Ok(Programs {
            far: gx.program(PROGRAM_FAR, &src, ENTRY_FAR)?,
            near: gx.program(PROGRAM_NEAR, &src, ENTRY_NEAR)?,
            blur: gx.program(PROGRAM_BLUR, &src, ENTRY_BLUR)?,
            upsample: gx.program(PROGRAM_UPSAMPLE, &src, ENTRY_UPSAMPLE)?,
        })
    }
}

/// Dispatches one band: far directions, near directions (by azimuth), blur, upsampling.
fn run_band(
    gx: &mut dyn GpuCtx,
    progs: &Programs,
    bufs: &Buffers,
    base: &Uniforms,
    out: Region,
    band: &Band,
) -> Result<(), GpuError> {
    let [_, oy] = out.world_px();
    let raw_h = u32::try_from(band.raw_h).map_err(|_| GpuError::Unsupported)?;
    let mut u = Uniforms {
        band_gy0: coord(band.raw_gy0)? as i32,
        raw_h,
        out_y0: coord(oy + i64::from(band.out_rows.start))? as i32,
        out_row0: band.out_rows.start,
        ..*base
    };
    coord(band.raw_gy0 * i64::from(base.stride))?;
    coord((band.raw_gy0 + band.raw_h) * i64::from(base.stride))?;
    let raw_grid = [base.raw_w, raw_h];
    for dir in 0..FAR_DIRS as u32 {
        u.dir = dir;
        gx.dispatch_rows(progs.far, &bufs.binds, &u.bytes(), raw_grid)?;
    }
    for dir in 0..base.near_n {
        u.dir = dir;
        gx.dispatch_rows(progs.near, &bufs.binds, &u.bytes(), raw_grid)?;
    }
    let blur_r = 2 * BLUR_RADIUS as u32;
    let blur_grid = [base.raw_w - blur_r, raw_h - blur_r];
    gx.dispatch_rows(progs.blur, &bufs.binds, &u.bytes(), blur_grid)?;
    let rows = band.out_rows.end - band.out_rows.start;
    gx.dispatch_rows(progs.upsample, &bufs.binds, &u.bytes(), [out.w, rows])?;
    Ok(())
}

/// The sky visibility of the horizon scan on `out`, on the GPU: the `ao` of
/// `terrane_light::horizon::horizon_scan(height, out, coarse, hp, None)` within
/// [`HORIZON_TOL`] (a Mask with unit Ratio). `height` is the fine field (channel 0 is read) on
/// the output's grid; `coarse` the coarse world field on a whole multiple of its pixel size.
/// Bent normal and horizon angles are not computed. Errors: settings the CPU refuses or
/// mismatched grids (`Validation`), no blur or a job outside the i32 range or the adapter's
/// buffer limits (`Unsupported`), and the GPU's own errors.
pub fn scan_ao(
    gx: &mut dyn GpuCtx,
    height: &Field,
    out: Region,
    coarse: Option<&CoarseHeights>,
    hp: &HorizonParams,
) -> Result<Field, GpuError> {
    hp.validate().map_err(invalid)?;
    if !height.region.same_grid(&out) || out.is_empty() {
        return Err(invalid(
            "horizon: output region not on the height field's grid",
        ));
    }
    if !hp.blur {
        return Err(GpuError::Unsupported);
    }
    let mut made = None;
    gx.cpu(&mut || made = Some(prepare(height, out, coarse, hp)));
    let pre = made.ok_or_else(|| invalid("horizon: host set-up did not run"))??;
    let grid = SampleGrid::new(out, hp.stride());
    let bands = grid.bands(out);
    let max_raw_h = bands.iter().map(|b| b.raw_h).max().unwrap_or(1);
    let max_raw_h = u32::try_from(max_raw_h).map_err(|_| GpuError::Unsupported)?;
    let bufs = buffers(gx, &pre, out, max_raw_h)?;
    let progs = Programs::new(gx)?;
    for band in &bands {
        run_band(gx, &progs, &bufs, &pre.base, out, band)?;
    }
    Ok(gx
        .readback(bufs.out, FieldKind::Mask, out)?
        .with_unit(Unit::Ratio))
}

/// The context field the node's scan reads: only when the march goes beyond the fine radius
/// (the node's rule).
fn far_context<'a>(
    ctx: &'a EvalCtx,
    s: &Settings,
    hp: &HorizonParams,
    px: f64,
) -> Option<&'a Field> {
    let needs_far = f64::from(hp.fine_radius_px) * px < s.radius_m;
    if needs_far {
        ctx.coarse("height")
    } else {
        None
    }
}

/// The coarse heights and their pyramid from the context field (host work).
fn coarse_heights(context: Option<&Field>, px: f64) -> Result<Option<CoarseHeights>, NodeError> {
    context
        .map(|c| CoarseHeights::new(coarse_on_lattice(c, px)?.as_ref()))
        .transpose()
}

/// The GPU kernel of `datamaps.occlusion` (far-field Halo node).
pub struct OcclusionKernel;

impl GpuKernel for OcclusionKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        &OCCLUSION_KSPEC
    }

    /// False for settings the CPU refuses (module docs).
    fn supports(&self, p: &Params, q: Quality, _l: LevelInfo, _c: &GpuCaps) -> bool {
        Settings::read(p).is_ok_and(|s| s.horizon(q, BUILD_HALO_PX).validate().is_ok())
    }

    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let s = Settings::read(ctx.p()).map_err(invalid)?;
        let hp = s.horizon(ctx.quality(), s.halo_px(r.px));
        let mut ao = {
            // `ctx` is read on the GPU lane; only plain fields go to the pool (plan 2.10, A5)
            let context = far_context(ctx, &s, &hp, r.px);
            let mut made = None;
            gx.cpu(&mut || made = Some(coarse_heights(context, r.px)));
            let coarse = made
                .ok_or_else(|| invalid("horizon: host set-up did not run"))?
                .map_err(invalid)?;
            let height = ctx
                .field("height")
                .ok_or_else(|| invalid("horizon: no input `height`"))?;
            scan_ao(gx, height, r, coarse.as_ref(), &hp)?
        };
        gx.cpu(&mut || {
            for v in ao.data_mut() {
                *v = s.shade(*v);
            }
        });
        ctx.set("mask", ao.with_unit(Unit::None));
        Ok(())
    }
}

/// The one instance of [`OcclusionKernel`].
pub static OCCLUSION_KERNEL: OcclusionKernel = OcclusionKernel;

/// Attaches the kernel of `datamaps.occlusion`.
pub(crate) fn attach(reg: &mut GpuRegistry) {
    reg.attach(&OCCLUSION_KERNEL);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::gpu::types::AdapterKind;
    use terrane_core::params::ParamValue;
    use terrane_pack_datamaps::occlusion as node;

    /// Number of interleaved rotations (the 4 x 4 block).
    const ROTATIONS: usize = 16;

    fn params() -> Params {
        Params::defaults(node::SPEC.params)
    }

    fn caps() -> GpuCaps {
        GpuCaps::portable("test", AdapterKind::Software)
    }

    #[test]
    fn spec_is_valid_and_matches_the_node() {
        assert!(OCCLUSION_KSPEC.problems().is_empty());
        let n = &node::SPEC;
        assert_eq!(OCCLUSION_KSPEC.type_id, n.type_id);
        assert_eq!(OCCLUSION_KSPEC.for_impl_version, n.impl_version);
        for o in OCCLUSION_KSPEC.outputs {
            assert!(n.outputs.iter().any(|no| no.id == o.id), "{}", o.id);
        }
        assert_eq!(n.outputs.len(), OCCLUSION_KSPEC.outputs.len());
        assert_eq!(HORIZON_TOL.max_abs, 2.0 / 255.0);
        assert_eq!(HORIZON_TOL.outlier_fraction, 0.0);
    }

    #[test]
    fn wgsl_matches_the_host_layout() {
        let code: String = HORIZON_WGSL
            .lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        for bad in ["sin(", "cos(", "f64", "exp(", "pow(", "tan(", "log("] {
            assert!(!code.contains(bad), "{bad}");
        }
        let members = code
            .split("struct HorizonUniforms {")
            .nth(1)
            .and_then(|s| s.split("};").next())
            .unwrap()
            .matches(':')
            .count();
        assert_eq!(members, UNIFORM_WORDS);
        for e in [ENTRY_FAR, ENTRY_NEAR, ENTRY_BLUR, ENTRY_UPSAMPLE] {
            assert!(code.contains(&format!("fn {e}(")), "{e}");
        }
        assert!(code.contains(&format!("const LEVEL_WORDS: u32 = {LEVEL_WORDS}u;")));
        assert!(code.contains(&format!("const RAW_CH: u32 = {RAW_CH}u;")));
        assert!(code.contains(&format!("const FAR_DIRS: u32 = {FAR_DIRS}u;")));
        assert!(code.contains(&format!("const BLUR_RADIUS: i32 = {BLUR_RADIUS};")));
        assert!(code.contains(&format!("const BLUR_TAPS: u32 = {}u;", BLUR_TAPS.len())));
    }

    #[test]
    fn settings_are_the_nodes() {
        for (radius, more, contrast) in [
            (1500.0, false, 1.0),
            (10.0, true, 0.5),
            (50_000.0, false, 3.0),
            (333.0, true, 1.0),
        ] {
            let p = params()
                .with("radius", ParamValue::Float(radius))
                .with("more_directions", ParamValue::Bool(more))
                .with("contrast", ParamValue::Float(contrast));
            let a = Settings::read(&p).unwrap();
            let b = node::Settings::read(&p).unwrap();
            assert_eq!(a.radius_m, b.radius_m);
            assert_eq!(a.more_directions, b.more_directions);
            assert_eq!(a.contrast, b.contrast);
            for px in [0.5, 1.0, 4.0, 16.0, 333.0, 4096.0] {
                assert_eq!(a.halo_px(px), b.halo_px(px), "{radius} {px}");
                for q in [Quality::Draft, Quality::Preview, Quality::Final] {
                    let h = a.halo_px(px);
                    assert_eq!(a.horizon(q, h), b.horizon(q, h));
                }
            }
            assert!(OCCLUSION_KERNEL.supports(&p, Quality::Final, LevelInfo::FINAL, &caps()));
        }
        let mut bad = params();
        bad.set("radius", ParamValue::Bool(true));
        assert!(!OCCLUSION_KERNEL.supports(&bad, Quality::Final, LevelInfo::FINAL, &caps()));
        let neg = params().with("radius", ParamValue::Float(-5.0));
        assert!(!OCCLUSION_KERNEL.supports(&neg, Quality::Draft, LevelInfo::FINAL, &caps()));
    }

    #[test]
    fn contrast_is_the_nodes() {
        let s = |k: f32| Settings {
            radius_m: 100.0,
            more_directions: false,
            contrast: k,
        };
        assert_eq!(s(1.0).shade(0.25), 0.25);
        assert_eq!(s(1.0).shade(f32::NAN), 0.0);
        assert_eq!(s(1.0).shade(1.5), 1.0);
        assert_eq!(s(2.0).shade(0.5).to_bits(), fmath::powf(0.5, 2.0).to_bits());
    }

    #[test]
    fn coarse_lattice_is_the_nodes() {
        use terrane_pack_datamaps::common;
        let f = Field::from_fn(
            FieldKind::Height,
            Region::on_grid(48.0, -5, 3, 20, 17),
            |x, y, _| (x * 3 + y * 7) as f32,
        );
        for fine in [48.0, 16.0, 12.0, 10.0, 7.0, 100.0] {
            let a = coarse_on_lattice(&f, fine).unwrap();
            let b = common::coarse_on_lattice(&f, fine).unwrap();
            assert_eq!(a.region, b.region, "{fine}");
            assert!(a.bits_eq(&b), "{fine}");
        }
        assert!(coarse_on_lattice(&f, 0.0).is_err());
    }

    #[test]
    fn step_ranges() {
        // radius below the near radius: only near steps
        let r = StepRanges::new(40.0, 1.0);
        assert_eq!(r.near_end as usize, steps_upto(40.0));
        assert_eq!(r.far_start, r.far_end);
        // a long radius: near up to 64 px, far beyond
        let r = StepRanges::new(5000.0, 4.0);
        assert_eq!(r.near_end as usize, steps_upto(NEAR_RADIUS_PX));
        assert_eq!(r.far_start, r.near_end);
        assert_eq!(r.far_end as usize, steps_upto(1250.0));
        assert!(r.max_level() >= 6);
    }

    #[test]
    fn level_words_follow_the_pyramid() {
        let f = Field::from_fn(
            FieldKind::Height,
            Region::on_grid(1.0, -7, 5, 23, 18),
            |x, y, _| {
                if x == 3 && y == 4 {
                    f32::NAN
                } else {
                    (x + 2 * y) as f32
                }
            },
        );
        let p = MaxPyramid::build(&f, 0).unwrap();
        let w = LevelWords::new(&p, 3).unwrap();
        assert_eq!(w.levels(), 3);
        for l in 0..3usize {
            let h = &w.headers[l * LEVEL_WORDS..(l + 1) * LEVEL_WORDS];
            let lv = p.level(l).unwrap();
            assert_eq!(
                h[0] as usize,
                (0..l)
                    .map(|k| p.level(k).unwrap().data().len())
                    .sum::<usize>()
            );
            assert_eq!(
                [h[1] as i32 as i64, h[2] as i32 as i64],
                lv.region.world_px()
            );
            // the full range is exactly the fully covered cells
            let [x0, y0] = lv.region.world_px();
            for cy in y0 - 1..y0 + lv.region.h as i64 + 1 {
                for cx in x0 - 1..x0 + lv.region.w as i64 + 1 {
                    let inside = cx >= h[5] as i32 as i64
                        && cx <= h[6] as i32 as i64
                        && cy >= h[7] as i32 as i64
                        && cy <= h[8] as i32 as i64;
                    assert_eq!(inside, p.full_cell(l, cx, cy), "{l} {cx} {cy}");
                }
            }
        }
        // non-finite input is -inf in the words (tested on the bits in the WGSL)
        assert!(w.data.iter().any(|b| *b == f32::NEG_INFINITY.to_bits()));
        assert!(coord(COORD_LIMIT).is_err());
        assert_eq!(coord(-3).unwrap() as i32, -3);
    }

    #[test]
    fn table_layout() {
        let fine = LevelWords {
            headers: vec![7; 2 * LEVEL_WORDS],
            data: vec![],
        };
        let (t, off) = table(16, Some(4), &fine, &LevelWords::default());
        assert_eq!(off.steps, 0);
        assert_eq!(off.coarse_level as usize, 2 * STEPS.len());
        assert_eq!(off.near, off.coarse_level + COARSE_LEVEL_WORDS as u32);
        assert_eq!(off.far as usize, off.near as usize + ROTATIONS * 16 * 2);
        assert_eq!(
            off.n2f as usize,
            off.far as usize + ROTATIONS * FAR_DIRS * 2
        );
        assert_eq!(off.fine_hdr as usize, off.n2f as usize + ROTATIONS * 16);
        assert_eq!(
            off.coarse_hdr as usize,
            off.fine_hdr as usize + 2 * LEVEL_WORDS
        );
        assert_eq!(off.taps, off.coarse_hdr);
        assert_eq!(t.len(), off.taps as usize + BLUR_TAPS.len());
        // step 20: distance and level of the CPU table
        assert_eq!(f32::from_bits(t[40]), STEPS[20].dist_px);
        assert_eq!(t[41], u32::from(STEPS[20].level));
        // coarse factor 4: levels 0 and 1 bilinear, level 2 reads coarse level 0
        let cl = &t[off.coarse_level as usize..];
        assert_eq!(cl[0] as i32, -1);
        assert_eq!(cl[1] as i32, -1);
        assert_eq!(cl[2] as i32, 0);
        assert_eq!(cl[4] as i32, 2);
        // direction 3 of rotation 5 is the CPU's
        let (near, _, _) = direction_tables(16);
        let i = off.near as usize + 2 * (5 * 16 + 3);
        assert_eq!(f32::from_bits(t[i]), near[5][3][0]);
        assert_eq!(f32::from_bits(t[i + 1]), near[5][3][1]);
        assert_eq!(ROTATIONS, terrane_light::horizon::ROTATION_4X4.len());
    }

    #[test]
    fn sample_grid_and_bands() {
        // half resolution at an odd offset: the CPU's grid (min, max + 1)
        let out = Region::on_grid(4.0, -7, 13, 300, 3001);
        let g = SampleGrid::new(out, 2);
        assert_eq!(g.min_x, -4);
        assert_eq!(g.max_x, (292i64).div_euclid(2) + 1);
        assert_eq!(g.bands(out).len(), 1);
        // a wide region at full resolution needs several bands
        let out = Region::on_grid(4.0, -7, 13, 2000, 3001);
        let g = SampleGrid::new(out, 1);
        let bands = g.bands(out);
        assert!(bands.len() > 1);
        assert_eq!(bands[0].out_rows.start, 0);
        assert_eq!(bands.last().unwrap().out_rows.end, out.h);
        for w in bands.windows(2) {
            assert_eq!(w[0].out_rows.end, w[1].out_rows.start);
        }
        for b in &bands {
            assert!((g.raw_w() * b.raw_h) as u64 <= BAND_SAMPLES, "{b:?}");
            // the band's blurred rows start at its first output row
            assert_eq!(b.raw_gy0, 13 + i64::from(b.out_rows.start) - BLUR_RADIUS);
            assert_eq!(
                b.raw_h,
                i64::from(b.out_rows.end - b.out_rows.start) + 2 * BLUR_RADIUS
            );
        }
        // full resolution: one band for a small region
        let out = Region::on_grid(1.0, 5, 5, 64, 64);
        let g = SampleGrid::new(out, 1);
        assert_eq!(g.up, 0);
        let b = g.bands(out);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].raw_h, 64 + 4);
        assert_eq!(g.raw_w(), 64 + 4);
    }

    #[test]
    fn uniform_bytes_in_order() {
        let u = Uniforms {
            stride: -2,
            dir: 5,
            fine_radius: 3.5,
            out_row0: 77,
            off: TableOffsets {
                taps: 999,
                ..TableOffsets::default()
            },
            ..Uniforms::default()
        };
        let b = u.bytes();
        let w = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(w(0) as i32, -2);
        assert_eq!(w(5), 5);
        assert_eq!(f32::from_bits(w(10)), 3.5);
        assert_eq!(w(19), 77);
        assert_eq!(w(27), 999);
    }
}
