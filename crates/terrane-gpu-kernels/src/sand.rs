//! GPU kernel of `aeolian.wind_sand`, tile phase only (pack aeolian N13, plan 3.13 and 2.10,
//! second set). Owner GP7.
//!
//! Methods: the avalanche steps relax the sand to the angle of repose like the slab model of
//! Werner ("Eolian dunes: computer simulations and attractor interpretation", Geology 23(12),
//! 1995); the ripples run across the wind with a wavelength of the `ripple_spacing` (Bagnold,
//! "The Physics of Blown Sand and Desert Dunes", 1941).
//!
//! `prepare` (the slab model of the dunes at the simulation resolution S) always runs on the
//! CPU (the structure rule of plan 2.10): the dune field is the CPU's on every path. The kernel
//! computes the **tile phase** like the CPU (`terrane_pack_aeolian::sand`):
//!
//! - **On the GPU** (`shaders/snow.wgsl` and `shaders/sand.wgsl`): the sand depth at S copied
//!   onto the window with a cubic B-spline (finer than S), the [`TILE_STEPS`] avalanche steps at
//!   the slip angle (the layered relaxation of [`crate::snow`]), then one pass over the request
//!   region: the slip face mask and the ripples. The ripple noise is world-anchored: the host
//!   gives the hashed lattice values, the noise cells and fractions of every column and row
//!   (f64 world coordinates, like the CPU) and the along-wind phase terms, so no world
//!   coordinate is a float on the GPU and tiles join without seams.
//! - **On the host** (evaluation pool): the bedrock (a crop of the input), the height
//!   (`bedrock + depth`), the sand mask, the shadow (a bilinear copy of the state), the mask set
//!   and the volume report (from the state, the CPU's value).
//!
//! At the pixel size of S or coarser the copy of the state is made on the host (no B-spline);
//! the avalanche steps and the last pass still run on the GPU, as on the CPU.
//!
//! # Tolerance
//!
//! The B-spline sum is f64 on the CPU and f32 here; the steps are f32 on both sides. The
//! ripples use `sin` on the GPU (gpu contract B4.2: a wider tolerance is written): its error
//! is far below the tolerance, because a ripple is at most 3.25 m high and the tolerance is a
//! share of the world height range. The kernel spec uses the plan's target for Jacobi
//! iterations (1e-3 of the scale at most, RMS 1e-4, outlier fraction 1e-4); measured values
//! are in `tests/sand_parity.rs` and the handoff note GP7.

use crate::invalid;
use crate::snow::{
    Layer, Rule, crop_vec, field_of, finite_copy, mask_set, nonneg, on_cpu, onto, onto_linear,
    same_px, tan_deg, uniforms, upload_f32,
};
use glam::DVec2;
use terrane_core::ctx::{EvalCtx, LevelInfo, Quality};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    GpuBind, GpuCaps, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuOutput, GpuTol, MIN_PX_FILTER,
    TolScale,
};
use terrane_core::gpu::wgsl;
use terrane_core::maskset::MaskSet;
use terrane_core::ops::{fmath, hash};
use terrane_core::params::Params;
use terrane_core::region::Region;

/// The WGSL of the last pass (joined after `COMMON` and `snow.wgsl`).
pub const SAND_WGSL: &str = include_str!("../shaders/sand.wgsl");
/// Entry and program id of the last pass.
pub const ENTRY_FINISH: &str = "finish";
pub const PROGRAM_FINISH: &str = "aeolian.sand.finish";
/// Avalanche steps of the tile phase (the pack's `sand::TILE_STEPS`).
pub const TILE_STEPS: u32 = 16;
/// Share of the excess moved per avalanche step (the pack's `sand::TILE_RATE`).
pub const TILE_RATE: f32 = 0.125;
/// Ripples appear from this many pixels per wavelength (the pack's `sand::RIPPLE_MIN_PX`).
pub const RIPPLE_MIN_PX: f32 = 2.5;
/// Values per column or row of the ripple tables (along-wind term, then cell and fraction of
/// the two noises).
pub const RIPPLE_VALUES: usize = 5;

/// Random-stream salt of the ripple noise (the pack's `SALT_RIPPLE`).
const SALT_RIPPLE: u32 = 0xae02;
/// Seed change of the second ripple noise (the pack's `SALT_RIPPLE_FINE`).
const SALT_RIPPLE_FINE: u64 = 0x5a5a;
/// Cell sizes of the two crest wobble noises in ripple spacings (the pack's `RIPPLE_WOBBLE`).
const WOBBLE_CELLS: [f64; 2] = [3.0, 9.0];

/// Tolerance of the plan's target for Jacobi iterations (plan 2.10).
pub const SAND_TOL: GpuTol = GpuTol {
    max_abs: 1e-3,
    rms: 1e-4,
    outlier_fraction: 1e-4,
};

const fn out(id: &'static str, scale: TolScale) -> GpuOutput {
    GpuOutput {
        id,
        scale,
        tol: SAND_TOL,
    }
}

static OUTPUTS: &[GpuOutput] = &[
    out("height", TolScale::HeightRange),
    out("sand_depth", TolScale::HeightRange),
    // bedrock is the input and shadow comes from the prepare state: the CPU's bits
    out("bedrock", TolScale::HeightRange),
    out("shadow", TolScale::One),
    out("slip_face", TolScale::One),
    // the masks input passed through, plus `sand` and `sand_depth`
    out("masks", TolScale::One),
];

/// The kernel spec of `aeolian.wind_sand` (impl_version 1), kernel version 1. Seven scratch
/// layers: bed, two sand buffers, the source block, the two outputs and the tables.
pub static SAND_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: OUTPUTS,
    min_px: MIN_PX_FILTER,
    scratch_layers: 7,
    ..GpuKernelSpec::new("aeolian.wind_sand", 1, 1)
};

/// The settings of the tile phase (the pack's `sand::Settings`, the part the tile phase uses).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Unit vector the wind blows to (east, north).
    pub wind: DVec2,
    pub slip_tan: f32,
    pub ripple_height: f32,
    pub ripple_spacing: f64,
    pub mask_depth: f32,
    pub seed: u64,
}

/// The settings of the node from its params and the node seed.
pub fn settings(p: &Params, node_seed: u64) -> Result<Settings, NodeError> {
    let (s, c) = fmath::sin_cos64(fmath::to_radians64(p.angle_deg("wind_from")?));
    Ok(Settings {
        wind: DVec2::new(-s, -c),
        slip_tan: tan_deg(p.angle_deg("slip_angle")?.clamp(5.0, 80.0)) as f32,
        ripple_height: p.float32("ripple_height")?.clamp(0.0, 5.0),
        ripple_spacing: p.float("ripple_spacing")?.clamp(0.2, 200.0),
        mask_depth: p.float32("mask_depth")?.max(1e-3),
        seed: hash::combine_seeds(node_seed, p.seed("seed")?),
    })
}

/// How much of the ripple shows at pixel size `px` (the pack's `ripple_fade`).
pub fn ripple_fade(s: &Settings, px: f64) -> f32 {
    let k = (s.ripple_spacing / px) as f32;
    fmath::saturate((k - RIPPLE_MIN_PX) / RIPPLE_MIN_PX)
}

/// The kernel of Wind Sand.
pub struct SandKernel;

/// The one instance of [`SandKernel`].
pub static SAND_KERNEL: SandKernel = SandKernel;

impl GpuKernel for SandKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        &SAND_KSPEC
    }

    /// False for settings the CPU refuses.
    fn supports(&self, p: &Params, _q: Quality, _l: LevelInfo, _c: &GpuCaps) -> bool {
        settings(p, 0).is_ok()
    }

    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let s = settings(ctx.p(), ctx.seed()).map_err(|e| invalid(format!("sand: {e}")))?;
        let state = |id: &str| {
            ctx.global_field(id)
                .ok_or_else(|| invalid(format!("aeolian.wind_sand: no prepare state `{id}`")))
        };
        let (sand_s, shadow_s) = (state("sand")?, state("shadow")?);
        let hin = ctx
            .field("height")
            .ok_or_else(|| invalid("aeolian.wind_sand: no height input"))?;
        let w = hin.region;
        let off = w
            .offset_of(&r)
            .filter(|_| w.contains_region(&r))
            .ok_or_else(|| {
                invalid(format!(
                    "aeolian.wind_sand: input region {w:?} does not cover {r:?}"
                ))
            })?;
        let bed = on_cpu(gx, || Ok(finite_copy(hin)))?;
        let finer = !same_px(r.px, sand_s.region.px) && r.px < sand_s.region.px;
        let mut layer = if finer {
            Layer::upsample(gx, sand_s, w, &bed)?
        } else {
            let sand = on_cpu(gx, || Ok(nonneg(onto(sand_s, w).data())))?;
            Layer::from_values(gx, w, &bed, &sand)?
        };
        let avalanche = Rule::Talus {
            tan: s.slip_tan,
            rate: TILE_RATE,
        };
        layer.relax(gx, avalanche, TILE_STEPS)?;
        let fin = finish(gx, &layer, &s, r, off)?;
        let masks_in = ctx.masks("masks");
        let o = on_cpu(gx, || outputs(&s, fin, &bed, w, r, shadow_s, masks_in))?;
        ctx.stat("sand_volume_m3", volume(sand_s));
        ctx.set("height", o.height);
        ctx.set("sand_depth", o.depth);
        ctx.set("bedrock", o.bedrock);
        ctx.set("shadow", o.shadow);
        ctx.set("slip_face", o.slip);
        ctx.set("masks", o.masks);
        Ok(())
    }
}

/// Sand volume of the state (m^3), the CPU's `volume_out`.
pub fn volume(sand: &Field) -> f64 {
    let p = sand.region;
    sand.data().iter().map(|v| f64::from(*v)).sum::<f64>() * p.px * p.px
}

/// The sand depth and the slip face mask on the request region, from the GPU.
struct Finished {
    depth: Vec<f32>,
    slip: Vec<f32>,
}

/// The last pass on the GPU: slip faces and ripples on `r` (at `off` in the window).
fn finish(
    gx: &mut dyn GpuCtx,
    layer: &Layer,
    s: &Settings,
    r: Region,
    off: [u32; 2],
) -> Result<Finished, GpuError> {
    let fade = ripple_fade(s, r.px);
    let ripples = fade > 0.0 && s.ripple_height > 0.0;
    let tab = on_cpu(gx, || {
        Ok(if ripples {
            RippleTables::new(s, r)
        } else {
            RippleTables::none(r)
        })
    })?;
    let mut k = vec![
        (1.0 / (2.0 * layer.w.px)) as f32,
        s.wind.x as f32,
        s.wind.y as f32,
        s.slip_tan,
        fade,
        if ripples { s.ripple_height } else { 0.0 },
    ];
    k.extend(tab.lattice_layout.map(|v| v as f32));
    let consts = upload_f32(gx, &k)?;
    let tx = upload_f32(gx, &tab.cols)?;
    let ty = upload_f32(gx, &tab.rows)?;
    let lat = upload_f32(gx, &tab.lattice)?;
    let depth = gx.alloc(r.w, r.h, 1)?;
    let slip = gx.alloc(r.w, r.h, 1)?;
    let prog = gx.program(
        PROGRAM_FINISH,
        &[wgsl::COMMON, crate::snow::SNOW_WGSL, SAND_WGSL],
        ENTRY_FINISH,
    )?;
    let binds = [
        GpuBind::read(consts),
        GpuBind::read(layer.bed),
        GpuBind::read(layer.cur),
        GpuBind::read_write(depth),
        GpuBind::read(tx),
        GpuBind::read(ty),
        GpuBind::read(lat),
        GpuBind::read_write(slip),
    ];
    let u = uniforms(layer.w.w, layer.w.h, [r.w, r.h, off[0], off[1]]);
    gx.dispatch_rows(prog, &binds, &u, [r.w, r.h])?;
    gx.checkpoint()?;
    let core = Region::on_grid(r.px, 0, 0, r.w, r.h);
    Ok(Finished {
        depth: gx.readback(depth, FieldKind::Height, core)?.data().to_vec(),
        slip: gx.readback(slip, FieldKind::Mask, core)?.data().to_vec(),
    })
}

/// The outputs of the node on `r`.
struct Outputs {
    height: Field,
    depth: Field,
    bedrock: Field,
    shadow: Field,
    slip: Field,
    masks: MaskSet,
}

/// The outputs on `r` from the GPU's depth and slip faces and the bed on the window `w`.
fn outputs(
    s: &Settings,
    fin: Finished,
    bed: &[f32],
    w: Region,
    r: Region,
    shadow_s: &Field,
    masks_in: Option<&MaskSet>,
) -> Result<Outputs, NodeError> {
    let bedrock = crop_vec(bed, w, r)?;
    let height: Vec<f32> = bedrock.iter().zip(&fin.depth).map(|(b, d)| b + d).collect();
    let shadow: Vec<f32> = onto_linear(shadow_s, r)
        .data()
        .iter()
        .map(|v| fmath::saturate(*v))
        .collect();
    let sand_mask: Vec<f32> = fin
        .depth
        .iter()
        .map(|d| fmath::saturate(d / s.mask_depth))
        .collect();
    let depth = field_of(FieldKind::Height, r, fin.depth)?;
    let masks = mask_set(
        masks_in,
        r,
        vec![
            ("sand", field_of(FieldKind::Mask, r, sand_mask)?),
            ("sand_depth", depth.clone()),
        ],
    )?;
    Ok(Outputs {
        height: field_of(FieldKind::Height, r, height)?,
        depth,
        bedrock: field_of(FieldKind::Height, r, bedrock)?,
        shadow: field_of(FieldKind::Mask, r, shadow)?,
        slip: field_of(FieldKind::Mask, r, fin.slip)?,
        masks,
    })
}

/// The host part of the ripples on a region: per column and per row the along-wind term and
/// the noise cells and fractions (f64 world coordinates, like the pack's `ripple`), and the
/// hashed values of the two noise lattices.
#[derive(Clone, Debug, PartialEq)]
pub struct RippleTables {
    /// [`RIPPLE_VALUES`] per column: fraction of `x * wind.x / spacing`, then for noise A and B
    /// the cell (relative to the lattice block) and the fraction.
    pub cols: Vec<f32>,
    /// The same per row, with `y * wind.y / spacing`.
    pub rows: Vec<f32>,
    /// Lattice A (`width_a` wide), then lattice B (`width_b` wide).
    pub lattice: Vec<f32>,
    /// Width of lattice A, start of lattice B, width of lattice B.
    pub lattice_layout: [u32; 3],
}

impl RippleTables {
    /// Tables of no ripples (the GPU reads none of them).
    pub fn none(r: Region) -> RippleTables {
        RippleTables {
            cols: vec![0.0; r.w as usize * RIPPLE_VALUES],
            rows: vec![0.0; r.h as usize * RIPPLE_VALUES],
            lattice: vec![0.0],
            lattice_layout: [1, 0, 1],
        }
    }

    pub fn new(s: &Settings, r: Region) -> RippleTables {
        let lambda = s.ripple_spacing;
        let xs: Vec<f64> = (0..i64::from(r.w))
            .map(|x| r.pixel_center(x, 0).x)
            .collect();
        let ys: Vec<f64> = (0..i64::from(r.h))
            .map(|y| r.pixel_center(0, y).y)
            .collect();
        let seeds = [s.seed, s.seed ^ SALT_RIPPLE_FINE];
        // per noise: the cell and fraction of every coordinate, and the first cell
        let cells = |v: &[f64], cell: f64| -> (Vec<(i64, f32)>, i64, i64) {
            let c: Vec<(i64, f32)> = v
                .iter()
                .map(|p| {
                    let x = p / cell;
                    let x0 = x.floor();
                    (x0 as i64, (x - x0) as f32)
                })
                .collect();
            let lo = c.iter().map(|v| v.0).min().unwrap_or(0);
            let hi = c.iter().map(|v| v.0).max().unwrap_or(0);
            (c, lo, hi)
        };
        let mut cols = vec![0.0f32; xs.len() * RIPPLE_VALUES];
        let mut rows = vec![0.0f32; ys.len() * RIPPLE_VALUES];
        for (i, x) in xs.iter().enumerate() {
            cols[i * RIPPLE_VALUES] = (x * s.wind.x / lambda).rem_euclid(1.0) as f32;
        }
        for (j, y) in ys.iter().enumerate() {
            rows[j * RIPPLE_VALUES] = (y * s.wind.y / lambda).rem_euclid(1.0) as f32;
        }
        let mut lattice = Vec::new();
        let mut layout = [0u32; 3];
        for (n, (&cell_l, &seed)) in WOBBLE_CELLS.iter().zip(&seeds).enumerate() {
            let cell = cell_l * lambda;
            let (cx, x0, x1) = cells(&xs, cell);
            let (cy, y0, y1) = cells(&ys, cell);
            let (lw, lh) = (x1 - x0 + 2, y1 - y0 + 2);
            if n == 0 {
                layout[0] = lw as u32;
            } else {
                layout[1] = lattice.len() as u32;
                layout[2] = lw as u32;
            }
            for b in 0..lh {
                for a in 0..lw {
                    lattice.push(hash::hash_unit(seed, SALT_RIPPLE, x0 + a, y0 + b, 0));
                }
            }
            for (i, (c, f)) in cx.iter().enumerate() {
                cols[i * RIPPLE_VALUES + 1 + 2 * n] = (c - x0) as f32;
                cols[i * RIPPLE_VALUES + 2 + 2 * n] = *f;
            }
            for (j, (c, f)) in cy.iter().enumerate() {
                rows[j * RIPPLE_VALUES + 1 + 2 * n] = (c - y0) as f32;
                rows[j * RIPPLE_VALUES + 2 + 2 * n] = *f;
            }
        }
        RippleTables {
            cols,
            rows,
            lattice,
            lattice_layout: layout,
        }
    }
}

/// Attaches the kernel of `aeolian.wind_sand`.
pub(crate) fn attach(reg: &mut GpuRegistry) {
    reg.attach(&SAND_KERNEL);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::params::ParamValue;
    use terrane_pack_aeolian::sand as node;

    fn defaults() -> Params {
        Params::defaults(node::SPEC.params)
    }

    #[test]
    fn spec_follows_the_node() {
        assert!(SAND_KSPEC.problems().is_empty());
        assert_eq!(SAND_KSPEC.type_id, node::SPEC.type_id);
        assert_eq!(SAND_KSPEC.for_impl_version, node::SPEC.impl_version);
        for o in node::SPEC.outputs {
            assert!(SAND_KSPEC.produces(o.id), "{}", o.id);
        }
    }

    #[test]
    fn settings_and_constants_are_the_packs() {
        assert_eq!(TILE_STEPS, node::TILE_STEPS);
        assert_eq!(TILE_RATE, node::TILE_RATE);
        assert_eq!(RIPPLE_MIN_PX, node::RIPPLE_MIN_PX);
        let p = defaults()
            .with("wind_from", ParamValue::Angle(33.0))
            .with("slip_angle", ParamValue::Angle(2.0))
            .with("ripple_height", ParamValue::Float(9.0));
        for p in [defaults(), p] {
            let (a, b) = (settings(&p, 17).unwrap(), node::settings(&p, 17).unwrap());
            assert_eq!(a.wind, b.wind);
            assert_eq!(a.slip_tan, b.slip_tan);
            assert_eq!(a.ripple_height, b.ripple_height);
            assert_eq!(a.ripple_spacing, b.ripple_spacing);
            assert_eq!(a.mask_depth, b.mask_depth);
            assert_eq!(a.seed, b.seed);
            for px in [0.5, 2.0, 4.0, 16.0] {
                assert_eq!(ripple_fade(&a, px), node::ripple_fade(&b, px));
            }
        }
    }

    /// The tables reproduce the CPU's ripple: a host evaluation of the WGSL formula with them
    /// equals `node::ripple` within f32 rounding.
    #[test]
    fn ripple_tables_reproduce_the_cpu_ripple() {
        let s = settings(&defaults().with("wind_from", ParamValue::Angle(250.0)), 5).unwrap();
        let b = node::settings(&defaults().with("wind_from", ParamValue::Angle(250.0)), 5).unwrap();
        let r = Region::on_grid(1.0, -70_003, 123_456, 40, 30);
        let t = RippleTables::new(&s, r);
        let [wa, start_b, wb] = t.lattice_layout;
        let noise = |base: u32, lw: u32, ix: f32, iy: f32, fx: f32, fy: f32| {
            let i = (base + iy as u32 * lw + ix as u32) as usize;
            let sx = fx * fx * (3.0 - 2.0 * fx);
            let sy = fy * fy * (3.0 - 2.0 * fy);
            let l = &t.lattice;
            let a = fmath::lerp(l[i], l[i + 1], sx);
            let c = fmath::lerp(l[i + lw as usize], l[i + lw as usize + 1], sx);
            fmath::lerp(a, c, sy)
        };
        let mut worst = 0.0f32;
        for y in 0..30usize {
            for x in 0..40usize {
                let (c, rr) = (&t.cols[x * RIPPLE_VALUES..], &t.rows[y * RIPPLE_VALUES..]);
                let va = noise(0, wa, c[1], rr[1], c[2], rr[2]);
                let vb = noise(start_b, wb, c[3], rr[3], c[4], rr[4]);
                let phase = (c[0] + rr[0] + va * 1.2 + vb * 0.8).fract();
                let tt = phase * std::f32::consts::TAU;
                let v = 0.5 * s.ripple_height * (tt.sin() + 0.3 * (2.0 * tt).sin());
                let cpu = node::ripple(&b, r.pixel_center(x as i64, y as i64));
                worst = worst.max((v - cpu).abs());
            }
        }
        assert!(worst < 1e-4 * s.ripple_height, "{worst}");
        let none = RippleTables::none(r);
        assert_eq!(none.cols.len(), 40 * RIPPLE_VALUES);
    }
}
