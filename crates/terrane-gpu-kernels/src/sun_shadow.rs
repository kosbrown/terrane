//! GPU kernel of `datamaps.sun_shadow` (pack datamaps N16, plan 2.6 and 2.10): soft sun
//! shadows as a per-sample march toward the sun. Owner GP8.
//!
//! The CPU reference is the sun sweep of `terrane_light::sun_sweep` (L1): the heights are
//! resampled onto a sun-aligned lattice, a windowed running maximum runs along each lattice
//! row (a sequential sweep), and the lit fraction is resampled back onto the pixels. A sweep
//! does not suit a GPU, so the WGSL (`shaders/sun_shadow.wgsl`) lets **every lattice sample
//! march toward the sun on its own**: it reads the `window` samples up-sun of it on its row
//! and keeps each limb's largest shadow height, which is the value the CPU's running maximum
//! holds at that sample. Blocks of 8 samples are skipped with a bound from the max mipmap of
//! the heights (level 4 of `terrane_light::pyramid::MaxPyramid`, built on the host) when they
//! cannot raise either limb's maximum (Tevs, Ihrke and Seidel, "Maximum mipmaps for fast,
//! accurate, and scalable dynamic height field rendering", I3D 2008). Beyond the window the
//! coarse sweep of the whole-world context field seeds the march at its up-sun end, as on the
//! CPU: `CoarseShadow::compute` runs on the host (`GpuCtx::cpu`, the context field is small)
//! and its two shadow heights go up as a field.
//!
//! **Positions are world-anchored.** A lattice sample `(i, j)` sits at world pixel coordinates
//! `i * a + j * b`. The host writes the exact products of every 64th lattice index and every
//! 64th world pixel as an integer plus a fraction ([`PosTable`]); the shader adds at most 63
//! steps in f32. So a sample's position depends only on `(i, j)`, never on the job's origin,
//! and tiles give the same bits as the whole image (rule 3b on the GPU path).
//!
//! # Tolerance (plan 2.10: far-field bound 4/255, difference reported)
//!
//! [`SHADOW_TOL`]: 4/255 at most and as RMS, and at most [`SHADOW_OUTLIER_FRACTION`] of the
//! pixels above it. The march finds the same occluders as the sweep, but in f32 where the CPU
//! uses f64 (positions, bilinear heights, shadow heights). Where a sample's height lies within
//! rounding of a limb's shadow height, a hard edge can fall on the other side of it: such
//! samples are rare (see the handoff note `docs/dev/handoff/GP8.md` for the measured counts),
//! and the outlier fraction allows them. Everything else is within about 1e-5.
//!
//! The `light` output (`lit * max(0, n . s)` with the Horn normal) is computed on the host from
//! the GPU's lit fraction, with the node's arithmetic.
//!
//! # What runs on the CPU instead
//!
//! Settings the CPU refuses, and jobs whose world indices leave `+-2^30` or whose buffers do not
//! fit the adapter (`Unsupported`: the node falls back to the CPU with one notice).
//!
//! # Speed (estimates)
//!
//! A sample costs up to `window` bilinear reads (252 at most for the node), fewer where the
//! max mipmap skips; the CPU sweep costs a few operations per sample but runs as a sequential
//! sweep per row. Plan 2.10 expects 10-40x on a discrete GPU (estimate, not measured here).
//! The lavapipe figures in the handoff note say nothing about GPU speed.

use crate::horizon::{channel0, coord};
use crate::invalid;
use terrane_core::ctx::{EvalCtx, LevelInfo, Quality};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    GpuBind, GpuBuf, GpuCaps, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuOutput, GpuProg,
    GpuTol, MIN_PX_SOURCE, TolScale,
};
use terrane_core::gpu::wgsl;
use terrane_core::ops::{fmath, gradient, par};
use terrane_core::params::Params;
use terrane_core::region::Region;
use terrane_light::horizon::BUILD_HALO_PX;
use terrane_light::pyramid::MaxPyramid;
use terrane_light::sun_pos::{SunDir, sun_position};
use terrane_light::sun_sweep::{CoarseShadow, SunShadowParams};

/// The WGSL of the kernel (joined after `COMMON`).
pub const SUN_SHADOW_WGSL: &str = include_str!("../shaders/sun_shadow.wgsl");
/// Entry of the lattice pass.
pub const ENTRY_LATTICE: &str = "lattice_lit";
/// Entry of the resampling pass.
pub const ENTRY_RESAMPLE: &str = "resample";
/// Program ids (name the cached pipelines).
pub const PROGRAM_LATTICE: &str = "datamaps.sun_shadow.lattice";
pub const PROGRAM_RESAMPLE: &str = "datamaps.sun_shadow.resample";
/// Words of the uniform block (`SunUniforms` in the WGSL).
pub const UNIFORM_WORDS: usize = 47;
/// Bytes of the uniform block.
pub const UNIFORM_BYTES: usize = UNIFORM_WORDS * 4;
/// Lattice indices and world pixels per entry of a position table (`BLOCK` in the WGSL).
pub const POS_BLOCK: i64 = 64;
/// Words of one position-table entry: two products, each as integer and fraction.
pub const POS_WORDS: usize = 4;
/// Max mipmap level of the skip bound (`SKIP_SHIFT` in the WGSL: cells of 16 x 16 px).
pub const SKIP_LEVEL: u32 = 4;
/// Largest lattice of one band: 2^24 samples (64 MiB of f32), below the portable binding
/// limit of 128 MiB.
pub const BAND_LATTICE: u64 = 1 << 24;
/// The node's longest full-resolution look up-sun in metres (`common::SHADOW_REACH_M` of pack
/// datamaps; a test checks both agree).
pub const SHADOW_REACH_M: f64 = 8192.0;
/// Fine pixels around the window that a lattice sample near the output can reach (the band's
/// margin of 2 px, the bilinear corner and rounding).
pub const SEED_MARGIN_PX: u32 = 4;
/// Scratch layers of a job: the lattice (up to twice the pixels at 45 degrees) and the heights.
pub const SCRATCH_LAYERS: u8 = 3;
/// Share of the pixels that may differ by more than 4/255 (hard edges where a height lies
/// within rounding of a shadow height).
pub const SHADOW_OUTLIER_FRACTION: f32 = 1e-3;

/// Tolerance of plan 2.10 for the far-field kernels: 4/255 of the 0..1 scale.
pub const SHADOW_TOL: GpuTol = GpuTol {
    max_abs: 4.0 / 255.0,
    rms: 4.0 / 255.0,
    outlier_fraction: SHADOW_OUTLIER_FRACTION,
};

static OUTPUTS: &[GpuOutput] = &[
    GpuOutput {
        id: "mask",
        scale: TolScale::One,
        tol: SHADOW_TOL,
    },
    GpuOutput {
        id: "light",
        scale: TolScale::One,
        tol: SHADOW_TOL,
    },
];

/// The kernel spec of `datamaps.sun_shadow`: impl_version 1 of the node, kernel version 1.
pub static SUN_SHADOW_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: OUTPUTS,
    min_px: MIN_PX_SOURCE,
    scratch_layers: SCRATCH_LAYERS,
    ..GpuKernelSpec::new("datamaps.sun_shadow", 1, 1)
};

/// The sun of Sun Shadow's and Light Bake's params (`sun_from`, `azimuth`, `elevation`,
/// `latitude`, `day`, `hour`), as the nodes read it.
pub fn sun_of(p: &Params) -> Result<SunDir, NodeError> {
    match p.choice("sun_from")? {
        "direction" => Ok(SunDir::new(p.angle_deg("azimuth")?, p.float("elevation")?)),
        "time" => Ok(sun_position(
            p.float("latitude")?,
            p.int("day")? as f64,
            p.float("hour")?,
        )),
        o => Err(NodeError::bad_param("sun_from", format!("unknown `{o}`"))),
    }
}

/// The halo of Sun Shadow in pixels at pixel size `px`: [`BUILD_HALO_PX`], at most
/// [`SHADOW_REACH_M`] metres, at least 8 px (the node's rule).
pub fn shadow_halo_px(px: f64) -> u32 {
    if !(px > 0.0 && px.is_finite()) {
        return 0;
    }
    let reach = (SHADOW_REACH_M / px).ceil();
    f64::from(BUILD_HALO_PX).min(reach).max(8.0) as u32
}

/// The sweep settings of the node at pixel size `px` (the window fills the halo).
pub fn shadow_params(sun: SunDir, softness_deg: f64, px: f64) -> SunShadowParams {
    SunShadowParams {
        sun,
        disc_radius_deg: softness_deg,
        window_px: u32::MAX,
    }
    .with_halo(shadow_halo_px(px))
}

/// Tangents of the upper and lower limb elevations (the CPU's `limb_tans`).
fn limb_tans(p: &SunShadowParams) -> [f64; 2] {
    let e = p.sun.elevation_deg;
    let r = p.disc_radius_deg;
    let t = |deg: f64| fmath::tan64(fmath::to_radians64(deg.clamp(-89.999, 89.999)));
    [t(e + r), t(e - r)]
}

/// Down-sun unit vector `a` and its left normal `b` (the CPU's sweep frame).
fn frame(sun: &SunDir) -> ([f64; 2], [f64; 2]) {
    let [sx, sy] = sun.horizontal();
    let a = [-sx, -sy];
    (a, [-a[1], a[0]])
}

/// The sun-aligned lattice that covers the pixel centres of a region, one sample of margin on
/// every side (the CPU's `lattice_bounds`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lattice {
    pub i0: i64,
    pub j0: i64,
    pub ni: u64,
    pub nj: u64,
}

impl Lattice {
    pub fn covering(region: Region, a: [f64; 2], b: [f64; 2]) -> Lattice {
        let [x0, y0] = region.world_px();
        let (x1, y1) = (x0 + i64::from(region.w) - 1, y0 + i64::from(region.h) - 1);
        let proj = |x: i64, y: i64, d: [f64; 2]| x as f64 * d[0] + y as f64 * d[1];
        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
        let range = |d: [f64; 2]| {
            corners
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &(x, y)| {
                    let v = proj(x, y, d);
                    (lo.min(v), hi.max(v))
                })
        };
        let (imin, imax) = range(a);
        let (jmin, jmax) = range(b);
        let i0 = imin.floor() as i64 - 1;
        let j0 = jmin.floor() as i64 - 1;
        Lattice {
            i0,
            j0,
            ni: (imax.ceil() as i64 + 2 - i0) as u64,
            nj: (jmax.ceil() as i64 + 2 - j0) as u64,
        }
    }

    /// Number of samples.
    pub fn len(&self) -> u64 {
        self.ni * self.nj
    }

    /// True if the lattice has no samples.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A table of the exact products `n * c1` and `n * c2` for every 64th integer `n`, each as an
/// i32 integer part and an f32 fraction in 0..1 (`table_entry` in the WGSL).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PosTable {
    /// Block of the first entry (`n = 64 * block`).
    pub b0: i64,
    pub words: Vec<u32>,
}

impl PosTable {
    /// The entries for every block that holds an integer of `lo ..= hi`.
    pub fn new(lo: i64, hi: i64, c1: f64, c2: f64) -> Result<PosTable, GpuError> {
        coord(lo)?;
        coord(hi)?;
        let b0 = lo.div_euclid(POS_BLOCK);
        let b1 = hi.div_euclid(POS_BLOCK);
        let mut words = Vec::with_capacity(((b1 - b0 + 1).max(0) as usize) * POS_WORDS);
        for b in b0..=b1 {
            let n = (b * POS_BLOCK) as f64;
            for c in [c1, c2] {
                let (i, f) = split(n * c)?;
                words.extend([i, f.to_bits()]);
            }
        }
        Ok(PosTable { b0, words })
    }
}

/// `v` as an i32 integer part (word) and an f32 fraction in 0..1.
fn split(v: f64) -> Result<(u32, f32), GpuError> {
    let mut fl = v.floor();
    let mut f = (v - fl) as f32;
    if f >= 1.0 {
        fl += 1.0;
        f = 0.0;
    }
    if !fl.is_finite() {
        return Err(GpuError::Unsupported);
    }
    Ok((coord(fl as i64)?, f))
}

/// The uniform block of one dispatch (`SunUniforms` in the WGSL, word for word).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Uniforms {
    pub lat_i0: i32,
    pub lat_j0: i32,
    pub lat_w: u32,
    pub lat_h: u32,
    /// First block and word offset of the tables of lattice i, lattice j, world x, world y.
    pub tables: TableHeads,
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub h_x0: i32,
    pub h_y0: i32,
    pub h_w: u32,
    pub h_h: u32,
    pub m_x0: i32,
    pub m_y0: i32,
    pub m_w: u32,
    pub m_h: u32,
    pub skip: u32,
    pub window: u32,
    pub step_u: f32,
    pub step_l: f32,
    pub tan_u: f32,
    pub tan_l: f32,
    pub px: f32,
    pub seed: u32,
    pub c_w: u32,
    pub c_h: u32,
    pub c_r: f32,
    pub c_q: [i32; 2],
    pub c_o: [f32; 2],
    pub out_x0: i32,
    pub band_y0: i32,
    pub out_w: u32,
    pub band_rows: u32,
    pub out_row0: u32,
    pub dark: u32,
    pub band_cols: u32,
    pub out_col0: u32,
}

impl Uniforms {
    /// The bytes of the block, little-endian words in the WGSL's order.
    pub fn bytes(&self) -> [u8; UNIFORM_BYTES] {
        let i = |v: i32| v as u32;
        let f = |v: f32| v.to_bits();
        let t = &self.tables;
        let words: [u32; UNIFORM_WORDS] = [
            i(self.lat_i0),
            i(self.lat_j0),
            self.lat_w,
            self.lat_h,
            i(t[0].0),
            t[0].1,
            i(t[1].0),
            t[1].1,
            i(t[2].0),
            t[2].1,
            i(t[3].0),
            t[3].1,
            f(self.a[0]),
            f(self.a[1]),
            f(self.b[0]),
            f(self.b[1]),
            i(self.h_x0),
            i(self.h_y0),
            self.h_w,
            self.h_h,
            i(self.m_x0),
            i(self.m_y0),
            self.m_w,
            self.m_h,
            self.skip,
            self.window,
            f(self.step_u),
            f(self.step_l),
            f(self.tan_u),
            f(self.tan_l),
            f(self.px),
            self.seed,
            self.c_w,
            self.c_h,
            f(self.c_r),
            i(self.c_q[0]),
            i(self.c_q[1]),
            f(self.c_o[0]),
            f(self.c_o[1]),
            i(self.out_x0),
            i(self.band_y0),
            self.out_w,
            self.band_rows,
            self.out_row0,
            self.dark,
            self.band_cols,
            self.out_col0,
        ];
        let mut b = [0u8; UNIFORM_BYTES];
        for (c, w) in b.chunks_exact_mut(4).zip(words) {
            c.copy_from_slice(&w.to_le_bytes());
        }
        b
    }
}

/// One band: a block of output pixels and its lattice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Band {
    /// Output rows (relative to the output region).
    pub rows: std::ops::Range<u32>,
    /// Output columns (relative to the output region).
    pub cols: std::ops::Range<u32>,
    pub lattice: Lattice,
}

/// The bands of the output: blocks of rows and columns, each small enough to keep its lattice
/// within [`BAND_LATTICE`] samples (the larger side is halved until it fits; a lattice grows
/// with the square of the block's width when the sun is diagonal). `Unsupported` if one pixel
/// does not fit.
pub fn bands(out: Region, a: [f64; 2], b: [f64; 2]) -> Result<Vec<Band>, GpuError> {
    let [ox, oy] = out.world_px();
    let block = |c0: u32, r0: u32, w: u32, h: u32| {
        Region::on_grid(out.px, ox + i64::from(c0), oy + i64::from(r0), w, h)
    };
    let (mut cols, mut rows) = (out.w.max(1), out.h.max(1));
    while Lattice::covering(block(0, 0, cols, rows), a, b).len() > BAND_LATTICE {
        if cols == 1 && rows == 1 {
            return Err(GpuError::Unsupported);
        }
        if cols >= rows {
            cols = cols.div_ceil(2);
        } else {
            rows = rows.div_ceil(2);
        }
    }
    let mut out_bands = Vec::new();
    for r0 in (0..out.h).step_by(rows as usize) {
        let h = rows.min(out.h - r0);
        for c0 in (0..out.w).step_by(cols as usize) {
            let w = cols.min(out.w - c0);
            out_bands.push(Band {
                rows: r0..r0 + h,
                cols: c0..c0 + w,
                lattice: Lattice::covering(block(c0, r0, w, h), a, b),
            });
        }
    }
    Ok(out_bands)
}

/// The host part of one job: tables, uniforms, max mipmap and coarse seed.
struct Prepared {
    table: Vec<u32>,
    maxes: Option<Field>,
    coarse: Option<Field>,
    base: Uniforms,
    bands: Vec<Band>,
}

/// First block and word offset of each of the four position tables (`Uniforms::tables`).
pub type TableHeads = [(i32, u32); 4];

/// The four position tables in one buffer, and their first blocks and offsets.
fn position_tables(
    out: Region,
    lattice: Lattice,
    a: [f64; 2],
    b: [f64; 2],
) -> Result<(Vec<u32>, TableHeads), GpuError> {
    let [ox, oy] = out.world_px();
    let i_hi = lattice.i0 + lattice.ni as i64;
    let j_hi = lattice.j0 + lattice.nj as i64;
    let parts = [
        PosTable::new(lattice.i0, i_hi, a[0], a[1])?,
        PosTable::new(lattice.j0, j_hi, b[0], b[1])?,
        PosTable::new(ox, ox + i64::from(out.w), a[0], b[0])?,
        PosTable::new(oy, oy + i64::from(out.h), a[1], b[1])?,
    ];
    let mut words = Vec::new();
    let mut heads = [(0i32, 0u32); 4];
    for (h, t) in heads.iter_mut().zip(&parts) {
        let off = u32::try_from(words.len()).map_err(|_| GpuError::Unsupported)?;
        *h = (coord(t.b0)? as i32, off);
        words.extend_from_slice(&t.words);
    }
    Ok((words, heads))
}

/// Level [`SKIP_LEVEL`] of the max pyramid of the heights, if the field is large enough to
/// have it.
fn skip_level(height: &Field) -> Result<Option<Field>, GpuError> {
    let p = MaxPyramid::build_levels(height, 0, SKIP_LEVEL).map_err(invalid)?;
    Ok(p.level(SKIP_LEVEL as usize).cloned())
}

/// Builds everything the dispatches need (host work, in the evaluation pool).
fn prepare(
    height: &Field,
    out: Region,
    coarse: Option<&CoarseShadow>,
    p: &SunShadowParams,
) -> Result<Prepared, GpuError> {
    let (a, b) = frame(&p.sun);
    let px = height.region.px;
    let field_lattice = Lattice::covering(height.region, a, b);
    // the CPU's window reaches back to the start of the field's lattice row at most
    let window = u64::from(p.window_px).min(field_lattice.ni + 1);
    let window = u32::try_from(window).map_err(|_| GpuError::Unsupported)?;
    let (table, tables) = position_tables(out, Lattice::covering(out, a, b), a, b)?;
    let tans = limb_tans(p);
    let [hx, hy] = height.region.world_px();
    let [ox, oy] = out.world_px();
    coord(ox)?;
    coord(hx + i64::from(height.region.w))?;
    coord(hy + i64::from(height.region.h))?;
    let maxes = skip_level(height)?;
    let (m_origin, m_size) = match &maxes {
        Some(m) => (m.region.world_px(), [m.region.w, m.region.h]),
        None => ([0, 0], [1, 1]),
    };
    let mut base = Uniforms {
        tables,
        a: a.map(|v| v as f32),
        b: b.map(|v| v as f32),
        h_x0: coord(hx)? as i32,
        h_y0: coord(hy)? as i32,
        h_w: height.region.w,
        h_h: height.region.h,
        m_x0: coord(m_origin[0])? as i32,
        m_y0: coord(m_origin[1])? as i32,
        m_w: m_size[0],
        m_h: m_size[1],
        skip: u32::from(maxes.is_some()),
        window,
        step_u: (px * tans[0]) as f32,
        step_l: (px * tans[1]) as f32,
        tan_u: tans[0] as f32,
        tan_l: tans[1] as f32,
        px: px as f32,
        out_w: out.w,
        dark: u32::from(p.sun.elevation_deg + p.disc_radius_deg <= 0.0),
        ..Uniforms::default()
    };
    coord(oy + i64::from(out.h))?;
    let use_seed = coarse.is_some() && p.window_px != u32::MAX;
    let coarse = match coarse {
        Some(c) if use_seed => seed_part(c.field(), out, window)?,
        _ => None,
    };
    if let Some(c) = &coarse {
        seed_uniforms(&mut base, c, px)?;
    }
    Ok(Prepared {
        table,
        maxes,
        coarse,
        base,
        bands: bands(out, a, b)?,
    })
}

/// The part of the coarse seed field that the lattice samples of `out` can read: the output
/// grown by the window and a margin, in coarse pixels, with 2 more coarse pixels for the
/// bilinear corner and rounding. The field's own edges stay where they are, so a read gives
/// the bits of the whole field (the whole context field of a far-away job can be larger than a
/// buffer). `None` where the part is empty: every read is then outside the field.
fn seed_part(c: &Field, out: Region, window: u32) -> Result<Option<Field>, GpuError> {
    let r = out.px / c.region.px;
    if !(r > 0.0 && r.is_finite()) {
        return Err(invalid("sun shadow: bad coarse pixel size"));
    }
    let reach = out.expand_px(window.saturating_add(SEED_MARGIN_PX));
    let [x0, y0] = reach.world_px();
    let lo = |v: i64| (v as f64 * r).floor() as i64 - 2;
    let hi = |v: i64| (v as f64 * r).ceil() as i64 + 2;
    let (cx0, cy0) = (lo(x0), lo(y0));
    let w = u32::try_from(hi(x0 + i64::from(reach.w)) - cx0).map_err(|_| GpuError::Unsupported)?;
    let h = u32::try_from(hi(y0 + i64::from(reach.h)) - cy0).map_err(|_| GpuError::Unsupported)?;
    let wanted = Region::on_grid(c.region.px, cx0, cy0, w, h);
    match wanted.intersect(&c.region) {
        Some(part) if part == c.region => Ok(Some(c.clone())),
        Some(part) => c.crop(&part).map(Some).map_err(invalid),
        None => Ok(None),
    }
}

/// The coarse seed's part of the uniforms: with `q = round(c0 / r)` and `o = q * r - c0`, the
/// CPU's coarse coordinate `(w + 0.5) * r - 0.5 - c0` of world pixel position `w` is
/// `(w_int - q) * r + o + (w_frac + 0.5) * r - 0.5`, with small terms only.
fn seed_uniforms(u: &mut Uniforms, c: &Field, fine_px: f64) -> Result<(), GpuError> {
    let r = fine_px / c.region.px;
    if !(r > 0.0 && r.is_finite()) {
        return Err(invalid("sun shadow: bad coarse pixel size"));
    }
    let origin = c.region.world_px();
    let mut q = [0i32; 2];
    let mut o = [0f32; 2];
    for k in 0..2 {
        let qk = (origin[k] as f64 / r).round();
        q[k] = coord(qk as i64)? as i32;
        o[k] = (qk * r - origin[k] as f64) as f32;
    }
    u.seed = 1;
    u.c_w = c.region.w;
    u.c_h = c.region.h;
    u.c_r = r as f32;
    u.c_q = q;
    u.c_o = o;
    Ok(())
}

/// The buffers of one job.
struct Buffers {
    binds: [GpuBind; 6],
    out: GpuBuf,
}

/// Uploads the tables and fields and allocates the lattice and the output.
fn buffers(
    gx: &mut dyn GpuCtx,
    pre: &Prepared,
    height: &Field,
    out: Region,
) -> Result<Buffers, GpuError> {
    let lattice = pre.bands.iter().map(|b| b.lattice.len()).max().unwrap_or(1);
    let seed_words = pre
        .coarse
        .as_ref()
        .map_or(1, |c| c.region.pixel_count() * u64::from(c.channels));
    let sizes = [
        pre.table.len() as u64,
        height.region.pixel_count(),
        seed_words,
        lattice,
        out.pixel_count(),
    ];
    if sizes.iter().any(|n| !gx.caps().fits_buffer(n * 4)) {
        return Err(GpuError::Unsupported);
    }
    let lat_w = pre.bands.iter().map(|b| b.lattice.ni).max().unwrap_or(1);
    let lat_h = lattice.div_ceil(lat_w.max(1));
    let tab = gx.upload_raw(&pre.table)?;
    let heights = gx.upload(height)?;
    // a buffer is never empty: one unused word without a max mipmap or a coarse seed
    let maxes = match &pre.maxes {
        Some(m) => gx.upload(m)?,
        None => gx.upload_raw(&[0])?,
    };
    let coarse = match &pre.coarse {
        Some(c) => gx.upload(c)?,
        None => gx.upload_raw(&[0])?,
    };
    let lat = gx.alloc(
        u32::try_from(lat_w).map_err(|_| GpuError::Unsupported)?,
        u32::try_from(lat_h).map_err(|_| GpuError::Unsupported)?,
        1,
    )?;
    let out_buf = gx.alloc(out.w, out.h, 1)?;
    Ok(Buffers {
        binds: [
            GpuBind::read(tab),
            GpuBind::read(heights),
            GpuBind::read(maxes),
            GpuBind::read(coarse),
            GpuBind::read_write(lat),
            GpuBind::read_write(out_buf),
        ],
        out: out_buf,
    })
}

/// The two programs of the kernel.
struct Programs {
    lattice: GpuProg,
    resample: GpuProg,
}

impl Programs {
    fn new(gx: &mut dyn GpuCtx) -> Result<Self, GpuError> {
        let src = [wgsl::COMMON, SUN_SHADOW_WGSL];
        Ok(Programs {
            lattice: gx.program(PROGRAM_LATTICE, &src, ENTRY_LATTICE)?,
            resample: gx.program(PROGRAM_RESAMPLE, &src, ENTRY_RESAMPLE)?,
        })
    }
}

/// Dispatches one band: the lattice pass (unless the sun is below the horizon), then the
/// resampling.
fn run_band(
    gx: &mut dyn GpuCtx,
    progs: &Programs,
    bufs: &Buffers,
    base: &Uniforms,
    out: Region,
    band: &Band,
) -> Result<(), GpuError> {
    let [ox, oy] = out.world_px();
    let rows = band.rows.end - band.rows.start;
    let cols = band.cols.end - band.cols.start;
    let l = band.lattice;
    let u = Uniforms {
        lat_i0: coord(l.i0)? as i32,
        lat_j0: coord(l.j0)? as i32,
        lat_w: u32::try_from(l.ni).map_err(|_| GpuError::Unsupported)?,
        lat_h: u32::try_from(l.nj).map_err(|_| GpuError::Unsupported)?,
        band_y0: coord(oy + i64::from(band.rows.start))? as i32,
        band_rows: rows,
        out_row0: band.rows.start,
        out_x0: coord(ox + i64::from(band.cols.start))? as i32,
        band_cols: cols,
        out_col0: band.cols.start,
        ..*base
    };
    coord(l.i0 + l.ni as i64)?;
    coord(l.j0 + l.nj as i64)?;
    if base.dark == 0 {
        gx.dispatch_rows(progs.lattice, &bufs.binds, &u.bytes(), [u.lat_w, u.lat_h])?;
    }
    gx.dispatch_rows(progs.resample, &bufs.binds, &u.bytes(), [cols, rows])
}

/// The lit fraction of the sun on `out`, on the GPU: `terrane_light::sun_sweep::sun_shadow(
/// height, out, coarse, p, None)` within [`SHADOW_TOL`] (a Mask with unit Ratio). `height`
/// (channel 0 is read) must cover `out` on the same grid; `coarse` is the coarse sweep of the
/// same sun, used with a finite window only. Errors: settings the CPU refuses, mismatched grids
/// or a coarse sweep of another sun (`Validation`), a job outside the i32 range or the adapter's
/// buffer limits (`Unsupported`), and the GPU's own errors.
pub fn sun_lit(
    gx: &mut dyn GpuCtx,
    height: &Field,
    out: Region,
    coarse: Option<&CoarseShadow>,
    p: &SunShadowParams,
) -> Result<Field, GpuError> {
    p.validate().map_err(invalid)?;
    if !height.region.same_grid(&out) || out.is_empty() {
        return Err(invalid(
            "sun shadow: output region not on the height field's grid",
        ));
    }
    if height.region.offset_of(&out).is_none() {
        return Err(invalid(
            "sun shadow: the height field must cover the output",
        ));
    }
    if let Some(c) = coarse
        && c.sun() != p.sun
    {
        return Err(invalid(
            "sun shadow: the coarse sweep was computed for another sun",
        ));
    }
    let height = channel0(height);
    let mut made = None;
    gx.cpu(&mut || made = Some(prepare(&height, out, coarse, p)));
    let pre = made.ok_or_else(|| invalid("sun shadow: host set-up did not run"))??;
    let bufs = buffers(gx, &pre, &height, out)?;
    let progs = Programs::new(gx)?;
    for band in &pre.bands {
        run_band(gx, &progs, &bufs, &pre.base, out, band)?;
    }
    Ok(gx
        .readback(bufs.out, FieldKind::Mask, out)?
        .with_unit(Unit::Ratio))
}

/// `x` clamped to 0..1, NaN to 0 (the node's `unit01`).
fn unit01(x: f32) -> f32 {
    if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) }
}

/// The node's direct light `lit * max(0, n . s)` (Horn normal `n`, sun vector `s`) on the
/// region of `lit`.
pub fn direct_light(height: &Field, lit: &Field, sun: SunDir) -> Result<Field, NodeError> {
    let out = lit.region;
    let n = gradient::normals(height, out)?;
    let s = sun.vector().map(|v| v as f32);
    let mut l = Field::new(FieldKind::Mask, out).with_unit(Unit::Ratio);
    let w = out.w as usize;
    let (nd, ld) = (n.data(), lit.data());
    par::for_rows_mut(&mut l, |rows, band| {
        let start = rows.start as usize * w;
        for (k, d) in band.iter_mut().enumerate() {
            let i = start + k;
            let c = nd[3 * i] * s[0] + nd[3 * i + 1] * s[1] + nd[3 * i + 2] * s[2];
            *d = unit01(ld[i] * c.max(0.0));
        }
    });
    Ok(l)
}

/// The settings of one Sun Shadow evaluation, read like the node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub sun: SunDir,
    pub softness_deg: f64,
}

impl Settings {
    /// Reads the node's params.
    pub fn read(p: &Params) -> Result<Self, NodeError> {
        Ok(Settings {
            sun: sun_of(p)?,
            softness_deg: p.float("softness")?,
        })
    }

    /// True if the whole sun disc is below the horizon (no coarse sweep is needed).
    pub fn below_horizon(&self) -> bool {
        self.sun.elevation_deg + self.softness_deg <= 0.0
    }
}

/// The GPU kernel of `datamaps.sun_shadow` (far-field Halo node).
pub struct SunShadowKernel;

impl GpuKernel for SunShadowKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        &SUN_SHADOW_KSPEC
    }

    /// False for settings the CPU refuses.
    fn supports(&self, p: &Params, _q: Quality, _l: LevelInfo, _c: &GpuCaps) -> bool {
        Settings::read(p)
            .is_ok_and(|s| shadow_params(s.sun, s.softness_deg, 1.0).validate().is_ok())
    }

    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let s = Settings::read(ctx.p()).map_err(invalid)?;
        let sp = shadow_params(s.sun, s.softness_deg, r.px);
        let lit = {
            // `ctx` is read on the GPU lane; only plain fields go to the pool (plan 2.10, A5)
            let context = ctx.coarse("height").filter(|_| !s.below_horizon());
            let mut made = None;
            gx.cpu(&mut || {
                made = Some(
                    context
                        .map(|c| CoarseShadow::compute(c, s.sun, s.softness_deg, None))
                        .transpose(),
                )
            });
            let coarse = made
                .ok_or_else(|| invalid("sun shadow: host set-up did not run"))?
                .map_err(invalid)?;
            let height = ctx
                .field("height")
                .ok_or_else(|| invalid("sun shadow: no input `height`"))?;
            sun_lit(gx, height, r, coarse.as_ref(), &sp)?
        };
        if ctx.wants("light") {
            let height = ctx
                .field("height")
                .ok_or_else(|| invalid("sun shadow: no input `height`"))?;
            let height = channel0(height);
            let mut made = None;
            gx.cpu(&mut || made = Some(direct_light(&height, &lit, s.sun)));
            let light = made
                .ok_or_else(|| invalid("sun shadow: host set-up did not run"))?
                .map_err(invalid)?;
            ctx.set("light", light);
        }
        ctx.set("mask", lit);
        Ok(())
    }
}

/// The one instance of [`SunShadowKernel`].
pub static SUN_SHADOW_KERNEL: SunShadowKernel = SunShadowKernel;

/// Attaches the kernel of `datamaps.sun_shadow`.
pub(crate) fn attach(reg: &mut GpuRegistry) {
    reg.attach(&SUN_SHADOW_KERNEL);
}

/// True if the WGSL `code` calls the function `name` (not a longer name that ends in it).
#[cfg(test)]
pub(crate) fn calls(code: &str, name: &str) -> bool {
    code.match_indices(&format!("{name}(")).any(|(i, _)| {
        !code[..i]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::gpu::types::AdapterKind;
    use terrane_core::params::ParamValue;
    use terrane_light::sun_sweep::NO_SHADOW_M;
    use terrane_pack_datamaps::common;
    use terrane_pack_datamaps::sun_shadow as node;

    fn params() -> Params {
        Params::defaults(node::SPEC.params)
    }

    fn caps() -> GpuCaps {
        GpuCaps::portable("test", AdapterKind::Software)
    }

    #[test]
    fn spec_is_valid_and_matches_the_node() {
        assert!(SUN_SHADOW_KSPEC.problems().is_empty());
        let n = &node::SPEC;
        assert_eq!(SUN_SHADOW_KSPEC.type_id, n.type_id);
        assert_eq!(SUN_SHADOW_KSPEC.for_impl_version, n.impl_version);
        assert_eq!(n.outputs.len(), SUN_SHADOW_KSPEC.outputs.len());
        for o in SUN_SHADOW_KSPEC.outputs {
            assert!(n.outputs.iter().any(|no| no.id == o.id), "{}", o.id);
        }
        assert_eq!(SHADOW_TOL.max_abs, 4.0 / 255.0);
    }

    #[test]
    fn wgsl_matches_the_host_layout() {
        let code: String = SUN_SHADOW_WGSL
            .lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        for bad in ["sin", "cos", "exp", "pow", "tan", "log", "sqrt"] {
            assert!(!calls(&code, bad), "{bad}");
        }
        assert!(!code.contains("f64"));
        let members = code
            .split("struct SunUniforms {")
            .nth(1)
            .and_then(|s| s.split("};").next())
            .unwrap()
            .matches(':')
            .count();
        assert_eq!(members, UNIFORM_WORDS);
        for e in [ENTRY_LATTICE, ENTRY_RESAMPLE] {
            assert!(code.contains(&format!("fn {e}(")), "{e}");
        }
        assert!(code.contains(&format!("const BLOCK: i32 = {POS_BLOCK};")));
        assert!(code.contains(&format!("const SKIP_SHIFT: u32 = {SKIP_LEVEL}u;")));
        assert!(code.contains(&format!("const NO_SHADOW_M: f32 = {NO_SHADOW_M:.1e};")));
    }

    #[test]
    fn settings_are_the_nodes() {
        for px in [0.5, 1.0, 16.0, 32.0, 333.0, 4096.0] {
            assert_eq!(shadow_halo_px(px), common::shadow_halo_px(px), "{px}");
            let sun = SunDir::new(123.0, 17.0);
            assert_eq!(
                shadow_params(sun, 0.4, px),
                node::shadow_params(sun, 0.4, px)
            );
        }
        assert_eq!(SHADOW_REACH_M, common::SHADOW_REACH_M);
        for (from, el) in [("direction", 25.0), ("time", 0.0), ("direction", -10.0)] {
            let p = params()
                .with("sun_from", ParamValue::Enum(from.into()))
                .with("elevation", ParamValue::Float(el));
            assert_eq!(sun_of(&p).unwrap(), common::sun_of(&p).unwrap());
            assert!(SUN_SHADOW_KERNEL.supports(&p, Quality::Final, LevelInfo::FINAL, &caps()));
        }
        let bad = params().with("softness", ParamValue::Float(45.0));
        assert!(!SUN_SHADOW_KERNEL.supports(&bad, Quality::Draft, LevelInfo::FINAL, &caps()));
    }

    #[test]
    fn lattice_covers_every_pixel_and_its_neighbours() {
        for az in [0.0, 33.0, 90.0, 225.0, 301.5] {
            let (a, b) = frame(&SunDir::new(az, 20.0));
            let r = Region::on_grid(2.0, -17, 40, 31, 9);
            let l = Lattice::covering(r, a, b);
            let [x0, y0] = r.world_px();
            for y in 0..r.h as i64 {
                for x in 0..r.w as i64 {
                    let (wx, wy) = ((x0 + x) as f64, (y0 + y) as f64);
                    let fi = (wx * a[0] + wy * a[1]).floor() as i64;
                    let fj = (wx * b[0] + wy * b[1]).floor() as i64;
                    assert!(fi >= l.i0 && fi + 1 < l.i0 + l.ni as i64);
                    assert!(fj >= l.j0 && fj + 1 < l.j0 + l.nj as i64);
                }
            }
        }
    }

    #[test]
    fn position_table_holds_exact_products() {
        let c = 0.707_106_781_186_547_5;
        let t = PosTable::new(-130, 200_000, c, -c).unwrap();
        assert_eq!(t.b0, -3);
        for n in [-192i64, 0, 64, 199_936] {
            let e = ((n / POS_BLOCK - t.b0) as usize) * POS_WORDS;
            let v = n as f64 * c;
            assert_eq!(t.words[e] as i32 as i64, v.floor() as i64);
            let f = f64::from(f32::from_bits(t.words[e + 1]));
            assert!((v.floor() + f - v).abs() < 1e-7 * v.abs().max(1.0));
            let w = -v;
            assert_eq!(t.words[e + 2] as i32 as i64, w.floor() as i64);
        }
        assert!(PosTable::new(0, 1 << 40, 1.0, 1.0).is_err());
        assert!(PosTable::new(-(1 << 40), 0, 1.0, 1.0).is_err());
    }

    #[test]
    fn bands_cover_the_rows_and_fit() {
        let (a, b) = frame(&SunDir::new(45.0, 20.0));
        let out = Region::on_grid(1.0, 3, -9, 6000, 300);
        let bs = bands(out, a, b).unwrap();
        assert!(bs.len() > 1);
        // every output pixel lies in exactly one band
        let mut hits = vec![0u8; out.pixel_count() as usize];
        for band in &bs {
            for y in band.rows.clone() {
                for x in band.cols.clone() {
                    hits[(y * out.w + x) as usize] += 1;
                }
            }
        }
        assert!(hits.iter().all(|n| *n == 1));
        assert!(bs.iter().all(|b| b.lattice.len() <= BAND_LATTICE));
        let small = Region::on_grid(1.0, 0, 0, 64, 64);
        assert_eq!(bands(small, a, b).unwrap().len(), 1);
    }

    #[test]
    fn uniform_bytes_in_order() {
        let u = Uniforms {
            lat_i0: -4,
            tables: [(1, 2), (3, 4), (5, 6), (7, 8)],
            window: 252,
            c_o: [0.5, -0.25],
            dark: 1,
            ..Uniforms::default()
        };
        let b = u.bytes();
        let w = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(w(0) as i32, -4);
        assert_eq!(w(4), 1);
        assert_eq!(w(11), 8);
        assert_eq!(w(25), 252);
        assert_eq!(f32::from_bits(w(38)), -0.25);
        assert_eq!(w(44), 1);
    }

    #[test]
    fn split_keeps_the_fraction_below_one() {
        let (i, f) = split(-0.000_000_000_1).unwrap();
        assert!((0.0..1.0).contains(&f));
        assert!(i as i32 == -1 || (i as i32 == 0 && f == 0.0));
        assert!(split(f64::NAN).is_err());
    }
}
