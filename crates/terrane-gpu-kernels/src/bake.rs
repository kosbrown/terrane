//! GPU kernel of `render.light_bake` (pack render N20, plan 2.6, 3.20 and 2.10): the light bake
//! with its three scans on the GPU. Owner GP8.
//!
//! The CPU reference is `terrane_light::bake::bake` (L2). Its cost lies in three marches per
//! pixel; they run on the GPU, and the pointwise rest runs on the host in the evaluation pool
//! (`GpuCtx::cpu`) with the CPU's own arithmetic:
//!
//! - **Sky visibility and bent normal**: the horizon scan of GP5 (`shaders/horizon.wgsl`:
//!   far-direction pass, blur and upsampling unchanged) plus the bent-normal entries of
//!   `shaders/bake.wgsl` (part 1), which replace GP5's near pass with one that also sums the
//!   bent normal, then blur and upsample it like the visibility (Landis, "Production-ready
//!   global illumination", SIGGRAPH 2002 course 16).
//! - **Sun shadow**: the march of [`crate::sun_shadow`] (GP8) with the bake's window and the
//!   coarse sweep of the context field.
//! - **Bounce**: the gather of `terrane_light::bake` (part 2 of `shaders/bake.wgsl`: 16 fixed
//!   azimuths, the band of sky each raised horizon hides sees the radiance of the terrain at
//!   that step; Mayaux, "Horizon-based indirect lighting", GPU Zen 2018; Jimenez et al.,
//!   "Practical real-time strategies for accurate indirect occlusion", 2016) on every second
//!   world pixel below `Quality::Final`, then depth-aware upsampling. Two bounces repeat it
//!   over the first bounce's light.
//! - **On the host**: the Horn normals, the direct and sky light (`albedo / pi * E` with the
//!   sky table's irradiance around the bent normal), the reflection of the bounce irradiance,
//!   and `combined = direct + sky + bounce` (one f32 sum per channel, the CPU's order), so the
//!   passes sum to the combined output exactly on the GPU path too.
//!
//! # Tolerance (plan 2.10: far-field bound 4/255, difference reported)
//!
//! [`BAKE_TOL`] (= [`crate::sun_shadow::SHADOW_TOL`]) for every output: the sky visibility and
//! the bounce are within about 1e-6 of the CPU (f32 where the CPU uses f64 in the bounce, half
//! angles instead of `atan`/`sin`/`cos` in the bent normal), and the shadow carries the sun
//! march's rare hard-edge outliers into `direct`, `shadow` and `combined`.
//!
//! # What runs on the CPU instead
//!
//! Settings the CPU refuses, a horizon scan without blur, and jobs whose world indices leave
//! `+-2^30` or whose buffers do not fit the adapter (`Unsupported`: the node falls back to the
//! CPU with one notice).

use crate::horizon::{
    self, ENTRY_BLUR, ENTRY_FAR, ENTRY_UPSAMPLE, HORIZON_WGSL, PROGRAM_BLUR, PROGRAM_FAR,
    PROGRAM_UPSAMPLE, RAW_CH, SampleGrid, channel0, coarse_on_lattice, coord,
};
use crate::invalid;
use crate::sun_shadow::{SHADOW_TOL, sun_lit, sun_of};
use std::borrow::Cow;
use std::f64::consts::PI;
use terrane_core::ctx::{EvalCtx, LevelInfo, Quality};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    GpuBind, GpuBuf, GpuCaps, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuOutput, GpuProg,
    GpuTol, MIN_PX_SOURCE, TolScale,
};
use terrane_core::gpu::wgsl;
use terrane_core::ops::gradient::normals;
use terrane_core::ops::{fmath, par};
use terrane_core::params::Params;
use terrane_core::region::Region;
use terrane_light::bake::{
    BakeInputs, BakeOutput, BakeSettings, Bounces, DEFAULT_ALBEDO, SkyLight,
};
use terrane_light::horizon::{
    BLUR_RADIUS, BUILD_HALO_PX, CoarseHeights, DEPTH_SIGMA_SAMPLES, FAR_DIRS, HorizonParams, STEPS,
};
use terrane_light::sky::{Atmosphere, SkyTable};
use terrane_light::sun_pos::SunDir;
use terrane_light::sun_sweep::CoarseShadow;

/// The WGSL of the kernel: the bent-normal passes and the bounce gather, cut at
/// [`GATHER_MARKER`].
pub const BAKE_WGSL: &str = include_str!("../shaders/bake.wgsl");
/// The line that starts the bounce gather in [`BAKE_WGSL`].
pub const GATHER_MARKER: &str = "// ==== bounce gather ====";
/// Entries of the bent-normal passes (joined after `horizon.wgsl`).
pub const ENTRY_NEAR_BENT: &str = "near_scan_bent";
pub const ENTRY_BLUR_BENT: &str = "blur_bent";
pub const ENTRY_UPSAMPLE_BENT: &str = "upsample_bent";
/// Entries of the bounce gather.
pub const ENTRY_GATHER: &str = "gather";
pub const ENTRY_GATHER_UPSAMPLE: &str = "gather_upsample";
/// Program ids (name the cached pipelines).
pub const PROGRAM_NEAR_BENT: &str = "render.light_bake.near_bent";
pub const PROGRAM_BLUR_BENT: &str = "render.light_bake.blur_bent";
pub const PROGRAM_UPSAMPLE_BENT: &str = "render.light_bake.upsample_bent";
pub const PROGRAM_GATHER: &str = "render.light_bake.gather";
pub const PROGRAM_GATHER_UPSAMPLE: &str = "render.light_bake.gather_upsample";
/// Words of the gather's uniform block (`GatherUniforms` in the WGSL).
pub const GATHER_UNIFORM_WORDS: usize = 20;
/// Channels of a bent normal in the far buffer's tail (`BENT_CH` in the WGSL).
pub const BENT_CH: u64 = 3;
/// Azimuths of the bounce gather (`GATHER_DIRS`; terrane_light's fixed 16).
pub const GATHER_DIRS: usize = 16;
/// Channels of a gather value (`VALUE_CH`).
pub const VALUE_CH: u8 = 3;
/// Scratch layers of a job (estimate): normals, light and bounce fields on the host side,
/// the horizon bands, the gather lattice.
pub const SCRATCH_LAYERS: u8 = 12;

/// Tolerance of every output: the far-field bound 4/255 of the sun march.
pub const BAKE_TOL: GpuTol = SHADOW_TOL;

const fn color(id: &'static str) -> GpuOutput {
    GpuOutput {
        id,
        scale: TolScale::One,
        tol: BAKE_TOL,
    }
}

static OUTPUTS: &[GpuOutput] = &[
    color("combined"),
    color("direct"),
    color("sky"),
    color("bounce"),
    color("shadow"),
    color("ao"),
    color("normal"),
];

/// The kernel spec of `render.light_bake`: impl_version 1 of the node, kernel version 1.
pub static LIGHT_BAKE_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: OUTPUTS,
    min_px: MIN_PX_SOURCE,
    scratch_layers: SCRATCH_LAYERS,
    ..GpuKernelSpec::new("render.light_bake", 1, 1)
};

/// The bent-normal part of [`BAKE_WGSL`].
pub fn bent_wgsl() -> &'static str {
    BAKE_WGSL
        .split_once(GATHER_MARKER)
        .map_or(BAKE_WGSL, |(a, _)| a)
}

/// The bounce-gather part of [`BAKE_WGSL`].
pub fn gather_wgsl() -> &'static str {
    BAKE_WGSL.split_once(GATHER_MARKER).map_or("", |(_, b)| b)
}

// ---- settings: the node's rules (pack render `light.rs`, `light_bake.rs`) --------------------

/// How far the full-resolution shadow sweep looks up-sun, in metres, at most (pack render's
/// `light::SHADOW_REACH_M`; a test checks both agree).
pub const SHADOW_REACH_M: f64 = 8192.0;
/// Smallest light halo in pixels (`light::MIN_LIGHT_HALO_PX`).
pub const MIN_LIGHT_HALO_PX: u32 = 8;
/// Largest bounce gather radius in pixels (`light::MAX_BOUNCE_PX`).
pub const MAX_BOUNCE_PX: u32 = 64;
/// Sun irradiance outside the atmosphere at brightness 1 (`light::SUN_SCALE`).
pub const SUN_SCALE: f32 = std::f32::consts::PI;

/// The settings of one Light Bake evaluation, read like the node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub sun: SunDir,
    pub softness_deg: f64,
    pub radius_m: f64,
    pub bounces: Bounces,
    pub bounce_radius_m: f64,
    pub brightness: f32,
}

impl Settings {
    /// Reads the node's params.
    pub fn read(p: &Params) -> Result<Self, NodeError> {
        let bounces = match p.choice("bounces")? {
            "off" => Bounces::Off,
            "one" => Bounces::One,
            "two" => Bounces::Two,
            o => return Err(NodeError::bad_param("bounces", format!("unknown `{o}`"))),
        };
        Ok(Settings {
            sun: sun_of(p)?,
            softness_deg: p.float("softness")?,
            radius_m: p.float("radius")?,
            bounces,
            bounce_radius_m: p.float("bounce_radius")?,
            brightness: p.float32("brightness")?,
        })
    }

    /// The bounce gather radius in pixels at pixel size `px` (1 ... [`MAX_BOUNCE_PX`]).
    pub fn bounce_px(&self, px: f64) -> u32 {
        if !(px > 0.0 && px.is_finite() && self.bounce_radius_m > 0.0) {
            return 1;
        }
        (self.bounce_radius_m / px)
            .ceil()
            .clamp(1.0, f64::from(MAX_BOUNCE_PX)) as u32
    }

    /// The pixels the bounces read around the output (the halo of the colour input).
    pub fn bounce_halo_px(&self, px: f64) -> u32 {
        self.bounces.count() * self.bake_template(Quality::Draft, px).bounce_reach_px()
    }

    /// The light part of the halo at pixel size `px`.
    pub fn light_halo_px(&self, px: f64) -> u32 {
        if !(px > 0.0 && px.is_finite()) {
            return MIN_LIGHT_HALO_PX;
        }
        let mut hp = HorizonParams::for_quality(Quality::Draft, self.radius_m);
        hp.fine_radius_px = (self.radius_m / px).ceil().clamp(0.0, 1.0e6) as u32;
        let horizon = hp.halo_px();
        let shadow = (SHADOW_REACH_M / px).ceil().min(1.0e6) as u32;
        horizon.max(shadow).clamp(MIN_LIGHT_HALO_PX, BUILD_HALO_PX)
    }

    /// The height halo of a bake at pixel size `px`.
    pub fn halo_px(&self, px: f64) -> u32 {
        self.light_halo_px(px) + self.bounce_halo_px(px)
    }

    /// Bake settings for a quality at pixel size `px`, limited to `halo` (tiles) or unlimited.
    pub fn bake_settings(
        &self,
        q: Quality,
        px: f64,
        halo: Option<u32>,
    ) -> Result<BakeSettings, NodeError> {
        let s = self.bake_template(q, px);
        let s = match halo {
            Some(h) => s.with_halo(h)?,
            None => s,
        };
        s.validate()?;
        Ok(s)
    }

    fn bake_template(&self, q: Quality, px: f64) -> BakeSettings {
        let mut s = BakeSettings::for_quality(q, self.sun, self.radius_m);
        s.bounces = self.bounces;
        s.bounce_radius_px = self.bounce_px(px);
        s.shadow.disc_radius_deg = self.softness_deg;
        s
    }

    /// Sun and sky of the default atmosphere at the node's brightness.
    pub fn sky_light(&self) -> SkyLight {
        let atm = Atmosphere::default();
        SkyLight::from_table(
            SkyTable::new(self.sun, &atm),
            &atm,
            SUN_SCALE * self.brightness,
        )
    }
}

// ---- sky visibility and bent normal: GP5's scan plus the bent-normal entries ---------------

/// The programs of the scan with the bent normal: GP5's far pass, blur and upsampling, and
/// the bent-normal entries.
struct ScanPrograms {
    far: GpuProg,
    near_bent: GpuProg,
    blur: GpuProg,
    blur_bent: GpuProg,
    upsample: GpuProg,
    upsample_bent: GpuProg,
}

impl ScanPrograms {
    fn new(gx: &mut dyn GpuCtx) -> Result<Self, GpuError> {
        let gp5 = [wgsl::COMMON, HORIZON_WGSL];
        let bent = [wgsl::COMMON, HORIZON_WGSL, bent_wgsl()];
        Ok(ScanPrograms {
            far: gx.program(PROGRAM_FAR, &gp5, ENTRY_FAR)?,
            near_bent: gx.program(PROGRAM_NEAR_BENT, &bent, ENTRY_NEAR_BENT)?,
            blur: gx.program(PROGRAM_BLUR, &gp5, ENTRY_BLUR)?,
            blur_bent: gx.program(PROGRAM_BLUR_BENT, &bent, ENTRY_BLUR_BENT)?,
            upsample: gx.program(PROGRAM_UPSAMPLE, &gp5, ENTRY_UPSAMPLE)?,
            upsample_bent: gx.program(PROGRAM_UPSAMPLE_BENT, &bent, ENTRY_UPSAMPLE_BENT)?,
        })
    }
}

/// The buffers of the scan: GP5's seven (the far buffer grown by the raw and blurred bent
/// normals) and the bent-normal output (RGBA).
struct ScanBuffers {
    binds: [GpuBind; 8],
    ao: GpuBuf,
    bent: GpuBuf,
}

/// The far buffer's channels per raw sample: GP5's far slopes, then (in the tail) the raw and
/// the blurred bent normal.
const FAR_TAIL_CH: u64 = FAR_DIRS as u64 + 2 * BENT_CH;

fn scan_buffers(
    gx: &mut dyn GpuCtx,
    pre: &horizon::Prepared,
    out: Region,
    max_raw_h: u32,
) -> Result<ScanBuffers, GpuError> {
    let raw_w = pre.base.raw_w;
    let raw_n = u64::from(raw_w) * u64::from(max_raw_h);
    let sizes = [
        pre.table.len() as u64,
        pre.fine.data.len() as u64,
        pre.coarse.data.len() as u64,
        raw_n * FAR_TAIL_CH,
        out.pixel_count() * 4,
    ];
    if sizes.iter().any(|n| !gx.caps().fits_buffer(n * 4)) {
        return Err(GpuError::Unsupported);
    }
    let tab = gx.upload_raw(&pre.table)?;
    let fine = gx.upload_raw(&pre.fine.data)?;
    let coarse = if pre.coarse.data.is_empty() {
        gx.upload_raw(&[0])?
    } else {
        gx.upload_raw(&pre.coarse.data)?
    };
    let far = gx.alloc(raw_w, max_raw_h, FAR_TAIL_CH as u8)?;
    let raw = gx.alloc(raw_w, max_raw_h, RAW_CH)?;
    let blurred = gx.alloc(raw_w, max_raw_h, RAW_CH)?;
    let ao = gx.alloc(out.w, out.h, 1)?;
    let bent = gx.alloc(out.w, out.h, 4)?;
    Ok(ScanBuffers {
        binds: [
            GpuBind::read(tab),
            GpuBind::read(fine),
            GpuBind::read(coarse),
            GpuBind::read_write(far),
            GpuBind::read_write(raw),
            GpuBind::read_write(blurred),
            GpuBind::read_write(ao),
            GpuBind::read_write(bent),
        ],
        ao,
        bent,
    })
}

/// Dispatches one band: far directions (GP5), near directions with the bent normal, blur of
/// both, upsampling of both.
fn scan_band(
    gx: &mut dyn GpuCtx,
    progs: &ScanPrograms,
    bufs: &ScanBuffers,
    base: &horizon::Uniforms,
    out: Region,
    band: &horizon::Band,
) -> Result<(), GpuError> {
    let [_, oy] = out.world_px();
    let raw_h = u32::try_from(band.raw_h).map_err(|_| GpuError::Unsupported)?;
    let mut u = horizon::Uniforms {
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
        gx.dispatch_rows(progs.near_bent, &bufs.binds, &u.bytes(), raw_grid)?;
    }
    let blur_r = 2 * BLUR_RADIUS as u32;
    let blur_grid = [base.raw_w - blur_r, raw_h - blur_r];
    gx.dispatch_rows(progs.blur, &bufs.binds, &u.bytes(), blur_grid)?;
    gx.dispatch_rows(progs.blur_bent, &bufs.binds, &u.bytes(), blur_grid)?;
    let grid = [out.w, band.out_rows.end - band.out_rows.start];
    gx.dispatch_rows(progs.upsample, &bufs.binds, &u.bytes(), grid)?;
    gx.dispatch_rows(progs.upsample_bent, &bufs.binds, &u.bytes(), grid)
}

/// The sky visibility (Mask, unit Ratio) and the unit bent normal (Color: x, y, z, 0) of the
/// horizon scan on `out`, on the GPU: `horizon_scan(height, out, coarse, hp, None)` with the
/// bent normal on, within [`BAKE_TOL`]. Errors as `horizon::scan_ao`.
pub fn scan_ao_bent(
    gx: &mut dyn GpuCtx,
    height: &Field,
    out: Region,
    coarse: Option<&CoarseHeights>,
    hp: &HorizonParams,
) -> Result<(Field, Field), GpuError> {
    hp.validate().map_err(invalid)?;
    if !height.region.same_grid(&out) || out.is_empty() {
        return Err(invalid(
            "light bake: output region not on the height field's grid",
        ));
    }
    if !hp.blur {
        return Err(GpuError::Unsupported);
    }
    let mut made = None;
    gx.cpu(&mut || made = Some(horizon::prepare(height, out, coarse, hp)));
    let mut pre = made.ok_or_else(|| invalid("light bake: host set-up did not run"))??;
    let grid = SampleGrid::new(out, hp.stride());
    let bands = grid.bands(out);
    let max_raw_h = bands.iter().map(|b| b.raw_h).max().unwrap_or(1);
    let max_raw_h = u32::try_from(max_raw_h).map_err(|_| GpuError::Unsupported)?;
    // the table words after the blur taps: where the raw and the blurred bent normals start
    let raw_n = u64::from(pre.base.raw_w) * u64::from(max_raw_h);
    let tail = raw_n * FAR_DIRS as u64;
    for start in [tail, tail + raw_n * BENT_CH] {
        pre.table
            .push(u32::try_from(start).map_err(|_| GpuError::Unsupported)?);
    }
    let bufs = scan_buffers(gx, &pre, out, max_raw_h)?;
    let progs = ScanPrograms::new(gx)?;
    for band in &bands {
        scan_band(gx, &progs, &bufs, &pre.base, out, band)?;
    }
    let ao = gx
        .readback(bufs.ao, FieldKind::Mask, out)?
        .with_unit(Unit::Ratio);
    let bent = gx.readback(bufs.bent, FieldKind::Color, out)?;
    Ok((ao, bent))
}

// ---- bounce gather ------------------------------------------------------------------------

/// The uniform block of the gather (`GatherUniforms` in the WGSL, word for word).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GatherUniforms {
    pub lat_x0: i32,
    pub lat_y0: i32,
    pub stride: i32,
    pub cols: u32,
    pub rows: u32,
    pub h_x0: i32,
    pub h_y0: i32,
    pub h_w: u32,
    pub h_h: u32,
    pub r_x0: i32,
    pub r_y0: i32,
    pub r_w: u32,
    pub r_h: u32,
    pub n_steps: u32,
    pub px: f32,
    pub sigma: f32,
    pub t_x0: i32,
    pub t_y0: i32,
    pub t_w: u32,
    pub scale: f32,
}

impl GatherUniforms {
    /// The bytes of the block, little-endian words in the WGSL's order.
    pub fn bytes(&self) -> [u8; GATHER_UNIFORM_WORDS * 4] {
        let i = |v: i32| v as u32;
        let words: [u32; GATHER_UNIFORM_WORDS] = [
            i(self.lat_x0),
            i(self.lat_y0),
            i(self.stride),
            self.cols,
            self.rows,
            i(self.h_x0),
            i(self.h_y0),
            self.h_w,
            self.h_h,
            i(self.r_x0),
            i(self.r_y0),
            self.r_w,
            self.r_h,
            self.n_steps,
            self.px.to_bits(),
            self.sigma.to_bits(),
            i(self.t_x0),
            i(self.t_y0),
            self.t_w,
            self.scale.to_bits(),
        ];
        let mut b = [0u8; GATHER_UNIFORM_WORDS * 4];
        for (c, w) in b.chunks_exact_mut(4).zip(words) {
            c.copy_from_slice(&w.to_le_bytes());
        }
        b
    }
}

/// The gather table: the step distances up to `radius_px` (pixels), then the unit vectors of
/// the 16 azimuths (the CPU's `Gather::new`).
pub fn gather_table(radius_px: u32) -> Vec<f32> {
    let mut t: Vec<f32> = STEPS
        .iter()
        .map(|s| s.dist_px)
        .filter(|d| f64::from(*d) <= f64::from(radius_px))
        .collect();
    for k in 0..GATHER_DIRS {
        let a = (k as f64 + 0.5) * 2.0 * PI / GATHER_DIRS as f64;
        let (s, c) = fmath::sin_cos64(a);
        t.extend([c as f32, s as f32]);
    }
    t
}

/// The world-aligned lattice of gather points around a region (the CPU's `SampleLattice`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GatherLattice {
    pub x0: i64,
    pub y0: i64,
    pub stride: i64,
    pub cols: i64,
    pub rows: i64,
}

impl GatherLattice {
    /// Lattice points whose bilinear cells cover every pixel of `r`.
    pub fn covering(r: Region, stride: i64) -> GatherLattice {
        let [rx, ry] = r.world_px();
        let x0 = rx.div_euclid(stride) * stride;
        let y0 = ry.div_euclid(stride) * stride;
        let x1 = (rx + i64::from(r.w) - 1).div_euclid(stride) * stride + stride;
        let y1 = (ry + i64::from(r.h) - 1).div_euclid(stride) * stride + stride;
        GatherLattice {
            x0,
            y0,
            stride,
            cols: (x1 - x0) / stride + 1,
            rows: (y1 - y0) / stride + 1,
        }
    }
}

/// The bounce irradiance (Color: r, g, b, 0) on `target` from the terrain radiance
/// `radiance` (Color, covering `target` plus the bounce reach), on the GPU: the CPU's
/// `gather_irradiance` within [`BAKE_TOL`].
pub fn gather_irradiance(
    gx: &mut dyn GpuCtx,
    height: &Field,
    radiance: &Field,
    target: Region,
    s: &BakeSettings,
) -> Result<Field, GpuError> {
    let stride: i64 = if s.bounce_half_res { 2 } else { 1 };
    let lat = GatherLattice::covering(target, stride);
    let table: Vec<u32> = gather_table(s.bounce_radius_px)
        .iter()
        .map(|v| v.to_bits())
        .collect();
    let n_steps = (table.len() - 2 * GATHER_DIRS) as u32;
    let [hx, hy] = height.region.world_px();
    let [rx, ry] = radiance.region.world_px();
    let [tx, ty] = target.world_px();
    for v in [
        lat.x0 + lat.cols * stride,
        lat.y0 + lat.rows * stride,
        hx + i64::from(height.region.w),
        hy + i64::from(height.region.h),
        rx + i64::from(radiance.region.w),
        ry + i64::from(radiance.region.h),
    ] {
        coord(v)?;
    }
    let cols = u32::try_from(lat.cols).map_err(|_| GpuError::Unsupported)?;
    let rows = u32::try_from(lat.rows).map_err(|_| GpuError::Unsupported)?;
    let u = GatherUniforms {
        lat_x0: coord(lat.x0)? as i32,
        lat_y0: coord(lat.y0)? as i32,
        stride: stride as i32,
        cols,
        rows,
        h_x0: coord(hx)? as i32,
        h_y0: coord(hy)? as i32,
        h_w: height.region.w,
        h_h: height.region.h,
        r_x0: coord(rx)? as i32,
        r_y0: coord(ry)? as i32,
        r_w: radiance.region.w,
        r_h: radiance.region.h,
        n_steps,
        px: height.region.px as f32,
        sigma: (DEPTH_SIGMA_SAMPLES * height.region.px * stride as f64) as f32,
        t_x0: coord(tx)? as i32,
        t_y0: coord(ty)? as i32,
        t_w: target.w,
        scale: (PI / GATHER_DIRS as f64) as f32,
    };
    let sizes = [
        height.region.pixel_count(),
        radiance.region.pixel_count() * 4,
        u64::from(cols) * u64::from(rows) * u64::from(VALUE_CH),
        target.pixel_count() * 4,
    ];
    if sizes.iter().any(|n| !gx.caps().fits_buffer(n * 4)) {
        return Err(GpuError::Unsupported);
    }
    let src = [wgsl::COMMON, gather_wgsl()];
    let gather = gx.program(PROGRAM_GATHER, &src, ENTRY_GATHER)?;
    let upsample = gx.program(PROGRAM_GATHER_UPSAMPLE, &src, ENTRY_GATHER_UPSAMPLE)?;
    let tab = gx.upload_raw(&table)?;
    let h = gx.upload(height)?;
    let r = gx.upload(radiance)?;
    let values = gx.alloc(cols, rows, VALUE_CH)?;
    let irr = gx.alloc(target.w, target.h, 4)?;
    let binds = [
        GpuBind::read(tab),
        GpuBind::read(h),
        GpuBind::read(r),
        GpuBind::read_write(values),
        GpuBind::read_write(irr),
    ];
    gx.dispatch_rows(gather, &binds, &u.bytes(), [cols, rows])?;
    gx.dispatch_rows(upsample, &binds, &u.bytes(), [target.w, target.h])?;
    gx.readback(irr, FieldKind::Color, target)
}

// ---- the bake -----------------------------------------------------------------------------

/// Channels 0 ... 2 of a field at a local pixel (zeros outside).
fn vec3_at(f: &Field, x: u32, y: u32) -> [f32; 3] {
    std::array::from_fn(|c| f.get(x, y, c as u8).unwrap_or(0.0))
}

/// Sets channel 3 of a Color field to 1.
fn set_alpha(f: &mut Field) {
    f.data_mut().chunks_exact_mut(4).for_each(|p| p[3] = 1.0);
}

/// `a + b` on `region` (both cover it; RGB summed, alpha 1).
fn add_fields(a: &Field, b: &Field, region: Region) -> Result<Field, NodeError> {
    let a = a.crop(&region)?;
    let b = b.crop(&region)?;
    let mut sum = Field::new(FieldKind::Color, region);
    for (i, v) in sum.data_mut().iter_mut().enumerate() {
        *v = a.data()[i] + b.data()[i];
    }
    set_alpha(&mut sum);
    Ok(sum)
}

/// The part of `r` inside the height field.
fn within(height: &Field, r: Region) -> Region {
    r.intersect(&height.region).unwrap_or(r)
}

/// Albedo look-up by world pixel (the CPU's `AlbedoMap`).
struct AlbedoMap<'a> {
    field: Option<&'a Field>,
}

impl<'a> AlbedoMap<'a> {
    fn new(field: Option<&'a Field>, needed: Region) -> Result<Self, NodeError> {
        if let Some(f) = field
            && (f.channels < 3 || f.region.offset_of(&needed).is_none())
        {
            return Err(NodeError::Contract(
                "light bake: the albedo must be RGB(A) on the height grid and cover the output plus the bounce reach".into(),
            ));
        }
        Ok(AlbedoMap { field })
    }

    fn at(&self, wx: i64, wy: i64) -> [f32; 3] {
        let Some(f) = self.field else {
            return [DEFAULT_ALBEDO; 3];
        };
        let [fx, fy] = f.region.world_px();
        std::array::from_fn(|c| f.get_clamped(wx - fx, wy - fy, c as u8))
    }
}

/// Lambert reflection of an irradiance field (channels 0 ... 2) as Color radiance.
fn reflect(irradiance: &Field, albedo: &AlbedoMap) -> Field {
    let region = irradiance.region;
    let [x0, y0] = region.world_px();
    let mut out = Field::new(FieldKind::Color, region);
    let w = region.w as usize;
    par::for_rows_mut(&mut out, |rows, band| {
        for (k, y) in rows.enumerate() {
            for x in 0..w {
                let e = vec3_at(irradiance, x as u32, y);
                let a = albedo.at(x0 + x as i64, y0 + y as i64);
                let i = (k * w + x) * 4;
                for c in 0..3 {
                    band[i + c] = a[c] / std::f32::consts::PI * e[c];
                }
                band[i + 3] = 1.0;
            }
        }
    });
    out
}

/// Geometry and visibility on the lit region.
struct Surface {
    normal: Field,
    ao: Field,
    bent: Field,
    lit: Field,
}

/// Direct and sky radiance on the surface's region (the CPU's `first_light`).
fn first_light(surface: &Surface, albedo: &AlbedoMap, light: &SkyLight) -> (Field, Field) {
    let region = surface.normal.region;
    let [x0, y0] = region.world_px();
    let sun = light.sun().vector().map(|v| v as f32);
    let sun_rgb = light.sun_irradiance();
    let mut direct = Field::new(FieldKind::Color, region);
    let mut sky = Field::new(FieldKind::Color, region);
    let w = region.w as usize;
    par::for_rows_mut_n(&mut [&mut direct, &mut sky], |rows, bands| {
        let [d_band, s_band] = bands else { return };
        for (k, y) in rows.enumerate() {
            for x in 0..w {
                let (xu, yu) = (x as u32, y);
                let n = vec3_at(&surface.normal, xu, yu);
                let b = vec3_at(&surface.bent, xu, yu);
                let lit = surface.lit.get(xu, yu, 0).unwrap_or(0.0);
                let ao = surface.ao.get(xu, yu, 0).unwrap_or(0.0);
                let cos = (n[0] * sun[0] + n[1] * sun[1] + n[2] * sun[2]).max(0.0) * lit;
                let e_sky = light.irradiance(b);
                let a = albedo.at(x0 + x as i64, y0 + y as i64);
                let i = (k * w + x) * 4;
                for c in 0..3 {
                    let brdf = a[c] / std::f32::consts::PI;
                    d_band[i + c] = brdf * sun_rgb[c] * cos;
                    s_band[i + c] = brdf * ao * e_sky[c];
                }
                d_band[i + 3] = 1.0;
                s_band[i + 3] = 1.0;
            }
        }
    });
    (direct, sky)
}

/// Checks settings, sun and coverage of the inputs (the CPU's `check_inputs`).
fn check_inputs(inputs: &BakeInputs, out: Region, s: &BakeSettings) -> Result<(), NodeError> {
    s.validate()?;
    if s.shadow.sun != inputs.light.sun() {
        return Err(NodeError::Contract(
            "light bake: the shadow's sun differs from the light's sun".into(),
        ));
    }
    if out.is_empty() || !inputs.height.region.same_grid(&out) {
        return Err(NodeError::Contract(
            "light bake: output region not on the height field's grid".into(),
        ));
    }
    if inputs.height.region.offset_of(&out).is_none() {
        return Err(NodeError::Contract(
            "light bake: the height field must cover the output region".into(),
        ));
    }
    Ok(())
}

/// Runs a host step in the evaluation pool and returns its result.
fn on_host<T: Send>(
    gx: &mut dyn GpuCtx,
    mut f: impl FnMut() -> Result<T, NodeError> + Send,
) -> Result<T, GpuError> {
    let mut made = None;
    gx.cpu(&mut || made = Some(f()));
    made.ok_or_else(|| invalid("light bake: host step did not run"))?
        .map_err(|e| match e {
            NodeError::Cancelled => GpuError::Cancelled,
            e => invalid(e),
        })
}

/// The bounce radiance on `out` (Color): `bounces` gathers on the GPU, each over the previous
/// light (the CPU's `bounce_light`).
fn bounce_light(
    gx: &mut dyn GpuCtx,
    height: &Field,
    light: (&Field, &Field),
    albedo: &AlbedoMap,
    out: Region,
    s: &BakeSettings,
) -> Result<Field, GpuError> {
    let (direct, sky) = light;
    let n = s.bounces.count();
    if n == 0 {
        let mut zero = Field::new(FieldKind::Color, out);
        set_alpha(&mut zero);
        return Ok(zero);
    }
    let mut radiance = on_host(gx, || add_fields(direct, sky, direct.region))?;
    let mut bounce = Field::new(FieldKind::Color, out);
    for k in 0..n {
        let target = within(height, out.expand_px((n - 1 - k) * s.bounce_reach_px()));
        let e = gather_irradiance(gx, height, &radiance, target, s)?;
        bounce = on_host(gx, || Ok(reflect(&e, albedo)))?;
        if k + 1 < n {
            radiance = on_host(gx, || {
                add_fields(&add_fields(direct, sky, target)?, &bounce, target)
            })?;
        }
    }
    Ok(bounce)
}

/// The bake of `terrane_light::bake::bake` on `out` with its scans on the GPU, within
/// [`BAKE_TOL`]; `combined` is the exact sum of the passes. Errors: the CPU's checks
/// (`Validation`), settings or jobs the kernel cannot run (`Unsupported`), and the GPU's own
/// errors.
pub fn bake_gpu(
    gx: &mut dyn GpuCtx,
    inputs: &BakeInputs,
    out: Region,
    s: &BakeSettings,
) -> Result<BakeOutput, GpuError> {
    check_inputs(inputs, out, s).map_err(invalid)?;
    let height = inputs.height;
    let lit_region = within(
        height,
        out.expand_px(s.bounces.count() * s.bounce_reach_px()),
    );
    let albedo = AlbedoMap::new(inputs.albedo, lit_region).map_err(invalid)?;
    let normal = on_host(gx, || normals(height, lit_region))?;
    let hp = HorizonParams {
        bent_normal: true,
        ..s.horizon
    };
    let (ao, bent) = scan_ao_bent(gx, height, lit_region, inputs.coarse_heights, &hp)?;
    let lit = sun_lit(gx, height, lit_region, inputs.coarse_shadow, &s.shadow)?;
    let surface = Surface {
        normal,
        ao,
        bent,
        lit,
    };
    let (direct, sky) = on_host(gx, || Ok(first_light(&surface, &albedo, inputs.light)))?;
    let bounce = bounce_light(gx, height, (&direct, &sky), &albedo, out, s)?;
    let (direct, sky, shadow, ao, normal) = on_host(gx, || {
        Ok((
            direct.crop(&out)?,
            sky.crop(&out)?,
            surface.lit.crop(&out)?,
            surface.ao.crop(&out)?,
            surface.normal.crop(&out)?,
        ))
    })?;
    let combined = on_host(gx, || {
        let mut combined = Field::new(FieldKind::Color, out);
        for (i, c) in combined.data_mut().iter_mut().enumerate() {
            *c = direct.data()[i] + sky.data()[i] + bounce.data()[i];
        }
        set_alpha(&mut combined);
        Ok(combined)
    })?;
    Ok(BakeOutput {
        combined,
        direct,
        sky,
        bounce,
        shadow,
        ao,
        normal,
    })
}

// ---- the kernel ---------------------------------------------------------------------------

/// The coarse heights and the coarse sun sweep of the context field (the node's rule).
fn coarse_light(
    c: &Field,
    px: f64,
    s: &Settings,
) -> Result<(CoarseHeights, CoarseShadow), NodeError> {
    let heights = CoarseHeights::new(coarse_on_lattice(c, px)?.as_ref())?;
    let shadow = CoarseShadow::compute(heights.heights(), s.sun, s.softness_deg, None)?;
    Ok((heights, shadow))
}

/// `f` on exactly `r` (borrowed when it already is, else cropped).
fn on_region<'a>(f: &'a Field, r: &Region) -> Result<Cow<'a, Field>, NodeError> {
    if f.region == *r {
        Ok(Cow::Borrowed(f))
    } else {
        f.crop(r).map(Cow::Owned)
    }
}

/// A one-channel field as a Mask clamped to 0 ... 1, NaN to 0 (the node's `as_mask`).
fn as_mask(f: &Field) -> Field {
    let mut m = Field::new(FieldKind::Mask, f.region).with_unit(Unit::None);
    for (d, s) in m.data_mut().iter_mut().zip(f.data()) {
        *d = if s.is_nan() { 0.0 } else { s.clamp(0.0, 1.0) };
    }
    m
}

/// The unit normal (3 channels) as a normal-map colour `0.5 + 0.5 n` (the node's
/// `encode_normal`).
fn encode_normal(normal: &Field) -> Field {
    let mut o = Field::new(FieldKind::Color, normal.region);
    let c = normal.channels as usize;
    for (px, n) in o
        .data_mut()
        .chunks_exact_mut(4)
        .zip(normal.data().chunks_exact(c))
    {
        for k in 0..3 {
            px[k] = 0.5 + 0.5 * n[k.min(c - 1)];
        }
        px[3] = 1.0;
    }
    o
}

/// The GPU kernel of `render.light_bake` (far-field Halo node).
pub struct LightBakeKernel;

impl GpuKernel for LightBakeKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        &LIGHT_BAKE_KSPEC
    }

    /// False for settings the CPU refuses.
    fn supports(&self, p: &Params, q: Quality, _l: LevelInfo, _c: &GpuCaps) -> bool {
        Settings::read(p).is_ok_and(|s| {
            s.bake_settings(q, 1.0, Some(s.halo_px(1.0)))
                .is_ok_and(|b| b.horizon.blur)
        })
    }

    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let s = Settings::read(ctx.p()).map_err(invalid)?;
        let bs = s
            .bake_settings(ctx.quality(), r.px, Some(s.halo_px(r.px)))
            .map_err(invalid)?;
        let out = {
            // `ctx` is read on the GPU lane; only plain fields go to the pool (plan 2.10, A5)
            let context = ctx.coarse("height");
            let height = ctx
                .field("height")
                .ok_or_else(|| invalid("light bake: no input `height`"))?;
            let color = ctx.field("color");
            let needed = r.expand_px(s.bounce_halo_px(r.px));
            let (light, coarse, height, albedo) = on_host(gx, || {
                let coarse = context.map(|c| coarse_light(c, r.px, &s)).transpose()?;
                let albedo = color.map(|f| on_region(f, &needed)).transpose()?;
                Ok((s.sky_light(), coarse, channel0(height), albedo))
            })?;
            let inputs = BakeInputs {
                height: &height,
                albedo: albedo.as_deref(),
                coarse_heights: coarse.as_ref().map(|c| &c.0),
                coarse_shadow: coarse.as_ref().map(|c| &c.1),
                light: &light,
            };
            bake_gpu(gx, &inputs, r, &bs)?
        };
        // every colour pass already has alpha 1 (the node's `opaque` changes nothing)
        let (shadow, ao, normal) = on_host(gx, || {
            Ok((
                as_mask(&out.shadow),
                as_mask(&out.ao),
                encode_normal(&out.normal),
            ))
        })?;
        ctx.set("combined", out.combined);
        for (id, f) in [
            ("direct", out.direct),
            ("sky", out.sky),
            ("bounce", out.bounce),
            ("shadow", shadow),
            ("ao", ao),
            ("normal", normal),
        ] {
            if ctx.wants(id) {
                ctx.set(id, f);
            }
        }
        Ok(())
    }
}

/// The one instance of [`LightBakeKernel`].
pub static LIGHT_BAKE_KERNEL: LightBakeKernel = LightBakeKernel;

/// Attaches the kernel of `render.light_bake`.
pub(crate) fn attach(reg: &mut GpuRegistry) {
    reg.attach(&LIGHT_BAKE_KERNEL);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::gpu::types::AdapterKind;
    use terrane_core::params::ParamValue;
    use terrane_pack_render::light;
    use terrane_pack_render::light_bake as node;

    fn params() -> Params {
        Params::defaults(node::SPEC.params)
    }

    fn caps() -> GpuCaps {
        GpuCaps::portable("test", AdapterKind::Software)
    }

    #[test]
    fn spec_is_valid_and_matches_the_node() {
        assert!(LIGHT_BAKE_KSPEC.problems().is_empty());
        let n = &node::SPEC;
        assert_eq!(LIGHT_BAKE_KSPEC.type_id, n.type_id);
        assert_eq!(LIGHT_BAKE_KSPEC.for_impl_version, n.impl_version);
        assert_eq!(n.outputs.len(), LIGHT_BAKE_KSPEC.outputs.len());
        for o in LIGHT_BAKE_KSPEC.outputs {
            assert!(n.outputs.iter().any(|no| no.id == o.id), "{}", o.id);
        }
    }

    #[test]
    fn wgsl_parts_match_the_host_layout() {
        let strip = |s: &str| -> String {
            s.lines()
                .map(|l| l.split("//").next().unwrap_or(""))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let bent = strip(bent_wgsl());
        let gather = strip(gather_wgsl());
        for code in [&bent, &gather] {
            for bad in ["sin", "cos", "exp", "pow", "tan", "log"] {
                assert!(!crate::sun_shadow::calls(code, bad), "{bad}");
            }
            assert!(!code.contains("f64"));
        }
        for e in [ENTRY_NEAR_BENT, ENTRY_BLUR_BENT, ENTRY_UPSAMPLE_BENT] {
            assert!(bent.contains(&format!("fn {e}(")), "{e}");
            assert!(!gather.contains(&format!("fn {e}(")), "{e}");
        }
        for e in [ENTRY_GATHER, ENTRY_GATHER_UPSAMPLE] {
            assert!(gather.contains(&format!("fn {e}(")), "{e}");
        }
        // the gather does not use the horizon scan's bindings
        assert!(!gather.contains("var<uniform> u:"));
        let members = gather
            .split("struct GatherUniforms {")
            .nth(1)
            .and_then(|s| s.split("};").next())
            .unwrap()
            .matches(':')
            .count();
        assert_eq!(members, GATHER_UNIFORM_WORDS);
        assert!(gather.contains(&format!("const GATHER_DIRS: u32 = {GATHER_DIRS}u;")));
        assert!(bent.contains(&format!("const BENT_CH: u32 = {BENT_CH}u;")));
    }

    #[test]
    fn settings_are_the_nodes() {
        for (bounces, radius, bounce_m) in [
            ("one", 1500.0, 500.0),
            ("off", 10.0, 1.0),
            ("two", 50_000.0, 9000.0),
        ] {
            let p = params()
                .with("bounces", ParamValue::Enum(bounces.into()))
                .with("radius", ParamValue::Float(radius))
                .with("bounce_radius", ParamValue::Float(bounce_m));
            let a = Settings::read(&p).unwrap();
            let b = node::Settings::read(&p).unwrap();
            assert_eq!(a.brightness, b.brightness);
            assert_eq!(a.sun, b.light.sun);
            for px in [1.0, 16.0, 300.0, 4096.0] {
                assert_eq!(a.halo_px(px), b.light.halo_px(px), "{px}");
                assert_eq!(a.bounce_halo_px(px), b.light.bounce_halo_px(px));
                for q in [Quality::Draft, Quality::Preview, Quality::Final] {
                    let h = Some(a.halo_px(px));
                    assert_eq!(
                        a.bake_settings(q, px, h).unwrap(),
                        b.light.bake_settings(q, px, h).unwrap()
                    );
                }
            }
            assert!(LIGHT_BAKE_KERNEL.supports(&p, Quality::Preview, LevelInfo::FINAL, &caps()));
        }
        assert_eq!(SHADOW_REACH_M, light::SHADOW_REACH_M);
        assert_eq!(MIN_LIGHT_HALO_PX, light::MIN_LIGHT_HALO_PX);
        assert_eq!(MAX_BOUNCE_PX, light::MAX_BOUNCE_PX);
        assert_eq!(SUN_SCALE, light::SUN_SCALE);
        let bad = params().with("bounces", ParamValue::Enum("many".into()));
        assert!(!LIGHT_BAKE_KERNEL.supports(&bad, Quality::Draft, LevelInfo::FINAL, &caps()));
    }

    #[test]
    fn gather_table_and_lattice() {
        let t = gather_table(48);
        let n = t.len() - 2 * GATHER_DIRS;
        assert!(n > 4 && t[..n].iter().all(|d| *d <= 48.0));
        assert!(t[..n].windows(2).all(|w| w[0] < w[1]));
        let first = [t[n], t[n + 1]];
        assert!((first[0] - fmath::cos(std::f32::consts::PI / 16.0)).abs() < 1e-6);
        let l = GatherLattice::covering(Region::on_grid(1.0, -3, 5, 10, 7), 2);
        assert_eq!((l.x0, l.y0), (-4, 4));
        assert_eq!(l.x0 + (l.cols - 1) * 2, 8);
        assert_eq!(l.y0 + (l.rows - 1) * 2, 12);
    }

    #[test]
    fn gather_uniform_bytes_in_order() {
        let u = GatherUniforms {
            lat_x0: -7,
            n_steps: 21,
            scale: 0.5,
            ..GatherUniforms::default()
        };
        let b = u.bytes();
        let w = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(w(0) as i32, -7);
        assert_eq!(w(13), 21);
        assert_eq!(f32::from_bits(w(19)), 0.5);
    }

    #[test]
    fn host_helpers_are_the_nodes() {
        let r = Region::on_grid(1.0, 0, 0, 3, 1);
        let n = Field::from_fn(FieldKind::Scalar, r, |x, _, _| x as f32 * 0.25);
        let m = as_mask(&Field::from_fn(FieldKind::Scalar, r, |x, _, _| {
            [f32::NAN, 2.0, 0.5][x as usize]
        }));
        assert_eq!(m.data(), &[0.0, 1.0, 0.5]);
        let three = {
            let mut f = Field::with_channels(FieldKind::Scalar, r, 3);
            for (i, v) in f.data_mut().iter_mut().enumerate() {
                *v = i as f32 * 0.1 - 0.4;
            }
            f
        };
        let enc = encode_normal(&three);
        assert!(enc.bits_eq(&node::encode_normal(&three)));
        assert_eq!(n.channels, 1);
    }
}
