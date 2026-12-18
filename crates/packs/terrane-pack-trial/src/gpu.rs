//! The two trial GPU kernels (plan 2.10, rule 12), attached through a `GpuRegistry` with
//! [`attach_gpu`]. They use only the `terrane_core::gpu` traits, so the pack stays wgpu-free; the
//! executor (terrane-gpu) runs them.
//!
//! - `trial.noise` (Pointwise source): the CPU builds the per-octave axis tables (lattice cell
//!   and smoothed fraction of every column and row, exactly as `noise::axis_table`), the kernel
//!   hashes the four lattice corners with the shared WGSL hash and blends them in the CPU's
//!   order of operations;
//! - `trial.blur` (Halo, maskable): the padded input is uploaded, a first dispatch makes the
//!   horizontal sums over the grown rows, a second the vertical sums times `inv_count`.
//!
//! The rule-12 checks on a device live in `tests/gpu_kernels.rs` (feature `gpu-tests`).

use crate::blur;
use crate::noise::{MAX_OCTAVES, NoiseParams, SALT, axis_table};
use terrane_core::ctx::{EvalCtx, LevelInfo, Quality};
use terrane_core::field::FieldKind;
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    GpuBind, GpuCaps, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuOutput, GpuTol, TolScale,
};
use terrane_core::gpu::wgsl;
use terrane_core::ops::hash::{cell_words, u64_words};
use terrane_core::params::Params;

fn invalid(e: impl std::fmt::Display) -> GpuError {
    GpuError::Validation(e.to_string())
}

// ---------------------------------------------------------------------------------------------
// trial.noise
// ---------------------------------------------------------------------------------------------

const NOISE_WGSL: &str = r#"
struct NoiseUniforms {
    seed: vec2<u32>,
    octaves: u32,
    scale: f32,
    weights: vec4<f32>,
    salt: u32,
    w: u32,
    h: u32,
    pad: u32,
};
@group(0) @binding(1) var<uniform> u: NoiseUniforms;
// per octave k and column x: cell lo, cell hi, bits of the smoothed fraction
@group(0) @binding(2) var<storage, read> xs: array<u32>;
@group(0) @binding(3) var<storage, read> ys: array<u32>;
@group(0) @binding(4) var<storage, read_write> out_height: array<f32>;

fn lattice(k: u32, cx: vec2<u32>, cy: vec2<u32>) -> f32 {
    return terrane_to_unit(terrane_hash(u.seed, u.salt + k, cx, cy, 0u));
}

fn mixf(a: f32, b: f32, t: f32) -> f32 {
    return a + (b - a) * t;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    var v: f32 = 0.0;
    for (var k: u32 = 0u; k < u.octaves; k = k + 1u) {
        let xi = (k * u.w + p.x) * 3u;
        let yi = (k * u.h + p.y) * 3u;
        let cx = vec2<u32>(xs[xi], xs[xi + 1u]);
        let cy = vec2<u32>(ys[yi], ys[yi + 1u]);
        let sx = bitcast<f32>(xs[xi + 2u]);
        let sy = bitcast<f32>(ys[yi + 2u]);
        let cx1 = cell_add(cx, cell_from_u32(1u));
        let cy1 = cell_add(cy, cell_from_u32(1u));
        let a = mixf(lattice(k, cx, cy), lattice(k, cx1, cy), sx);
        let b = mixf(lattice(k, cx, cy1), lattice(k, cx1, cy1), sx);
        v = v + u.weights[k] * mixf(a, b, sy);
    }
    out_height[terrane_index(p, terrane_strip.grid.x, 1u, 0u)] = v * u.scale;
}
"#;

/// The axis table of every octave as words: cell lo, cell hi, fraction bits.
pub(crate) fn table_words(np: &NoiseParams, first: i64, n: u32, px: f64) -> Vec<u32> {
    let mut words = Vec::with_capacity(np.octaves as usize * n as usize * 3);
    for k in 0..np.octaves {
        for c in axis_table(first, n, px, np.octave(k).0) {
            let [lo, hi] = cell_words(c.cell);
            words.extend_from_slice(&[lo, hi, c.s.to_bits()]);
        }
    }
    words
}

pub(crate) fn noise_uniforms(np: &NoiseParams, w: u32, h: u32) -> Vec<u8> {
    let mut b = Vec::with_capacity(48);
    for x in u64_words(np.seed) {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b.extend_from_slice(&np.octaves.to_le_bytes());
    b.extend_from_slice(&np.scale().to_le_bytes());
    for k in 0..MAX_OCTAVES {
        let wk = if k < np.octaves { np.octave(k).1 } else { 0.0 };
        b.extend_from_slice(&wk.to_le_bytes());
    }
    for x in [SALT, w, h, 0] {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b
}

static HEIGHT_OUT: &[GpuOutput] = &[GpuOutput {
    id: "height",
    scale: TolScale::HeightRange,
    tol: GpuTol::SMOOTH,
}];

/// The kernel spec of `trial.noise`.
pub static NOISE_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: HEIGHT_OUT,
    min_px: 64,
    ..GpuKernelSpec::new("trial.noise", 1, 1)
};

/// The GPU kernel of `trial.noise` (Pointwise source).
pub struct NoiseKernel;

impl GpuKernel for NoiseKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        &NOISE_KSPEC
    }
    fn supports(&self, _p: &Params, _q: Quality, _l: LevelInfo, _c: &GpuCaps) -> bool {
        true
    }
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let np = NoiseParams::from_params(ctx.p(), ctx.seed()).map_err(invalid)?;
        let [ix, iy] = ctx.world_px();
        let xs = gx.upload_raw(&table_words(&np, ix, r.w, r.px))?;
        let ys = gx.upload_raw(&table_words(&np, iy, r.h, r.px))?;
        let out = gx.alloc(r.w, r.h, 1)?;
        let p = gx.program(
            "trial.noise",
            &[wgsl::COMMON, wgsl::CELL, wgsl::HASH, NOISE_WGSL],
            "main",
        )?;
        gx.dispatch_rows(
            p,
            &[
                GpuBind::read(xs),
                GpuBind::read(ys),
                GpuBind::read_write(out),
            ],
            &noise_uniforms(&np, r.w, r.h),
            [r.w, r.h],
        )?;
        let f = gx.readback(out, FieldKind::Height, r)?;
        ctx.set("height", f);
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// trial.blur
// ---------------------------------------------------------------------------------------------

const BLUR_WGSL: &str = r#"
struct BlurUniforms {
    sw: u32,
    ax: u32,
    ay: u32,
    taps: u32,
    w: u32,
    inv: f32,
    pad0: u32,
    pad1: u32,
};
@group(0) @binding(1) var<uniform> u: BlurUniforms;
@group(0) @binding(2) var<storage, read> src: array<f32>;
@group(0) @binding(3) var<storage, read_write> tmp: array<f32>;
@group(0) @binding(4) var<storage, read_write> out_height: array<f32>;

// horizontal sums: rows of the grown region, columns of the output
@compute @workgroup_size(8, 8, 1)
fn horizontal(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let base = (u.ay + p.y) * u.sw + u.ax + p.x;
    var s: f32 = 0.0;
    for (var k: u32 = 0u; k < u.taps; k = k + 1u) {
        s = s + src[base + k];
    }
    tmp[p.y * u.w + p.x] = s;
}

// vertical sums of the horizontal sums, times 1 / taps^2
@compute @workgroup_size(8, 8, 1)
fn vertical(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    var s: f32 = 0.0;
    for (var k: u32 = 0u; k < u.taps; k = k + 1u) {
        s = s + tmp[(p.y + k) * u.w + p.x];
    }
    out_height[p.y * u.w + p.x] = s * u.inv;
}
"#;

/// The kernel spec of `trial.blur`.
pub static BLUR_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: HEIGHT_OUT,
    min_px: 64,
    ..GpuKernelSpec::new("trial.blur", 1, 1)
};

/// The GPU kernel of `trial.blur` (Halo, two dispatches).
pub struct BlurKernel;

impl GpuKernel for BlurKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        &BLUR_KSPEC
    }
    fn supports(&self, _p: &Params, _q: Quality, _l: LevelInfo, _c: &GpuCaps) -> bool {
        true
    }
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let rad = blur::radius_px(ctx.p(), r.px).map_err(invalid)?;
        let src = ctx
            .field("height")
            .ok_or_else(|| invalid("trial.blur: no input `height`"))?
            .clone();
        let grown = r.expand_px(rad);
        let [ax, ay] = src
            .region
            .offset_of(&grown)
            .ok_or_else(|| invalid("trial.blur: the input does not cover the grown region"))?;
        if src.channels != 1 {
            return Err(invalid("trial.blur: one channel expected"));
        }
        let taps = 2 * rad + 1;
        let sb = gx.upload(&src)?;
        let tb = gx.alloc(r.w, grown.h, 1)?;
        let ob = gx.alloc(r.w, r.h, 1)?;
        let mut u = Vec::with_capacity(32);
        for x in [src.region.w, ax, ay, taps, r.w] {
            u.extend_from_slice(&x.to_le_bytes());
        }
        u.extend_from_slice(&blur::inv_count(rad).to_le_bytes());
        u.extend_from_slice(&[0u8; 8]);
        let binds = [
            GpuBind::read(sb),
            GpuBind::read_write(tb),
            GpuBind::read_write(ob),
        ];
        let h = gx.program("trial.blur.h", &[wgsl::COMMON, BLUR_WGSL], "horizontal")?;
        gx.dispatch_rows(h, &binds, &u, [r.w, grown.h])?;
        let v = gx.program("trial.blur.v", &[wgsl::COMMON, BLUR_WGSL], "vertical")?;
        gx.dispatch_rows(v, &binds, &u, [r.w, r.h])?;
        let f = gx.readback(ob, FieldKind::Height, r)?;
        ctx.set("height", f);
        Ok(())
    }
}

/// The one instance of [`NoiseKernel`].
pub static NOISE_KERNEL: NoiseKernel = NoiseKernel;
/// The one instance of [`BlurKernel`].
pub static BLUR_KERNEL: BlurKernel = BlurKernel;

/// Attaches both trial kernels (`trial.noise`, `trial.blur`) to a GPU registry. A registry made
/// with node information refuses a kernel whose node is missing or stale (see
/// [`GpuRegistry::problems`]).
pub fn attach_gpu(k: &mut GpuRegistry) {
    k.attach(&NOISE_KERNEL);
    k.attach(&BLUR_KERNEL);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noise;
    use terrane_core::region::Region;
    use terrane_core::registry::Registry;

    #[test]
    fn kernel_specs_match_the_nodes() {
        assert_eq!(NOISE_KSPEC.type_id, noise::SPEC.type_id);
        assert_eq!(NOISE_KSPEC.for_impl_version, noise::SPEC.impl_version);
        assert_eq!(BLUR_KSPEC.type_id, blur::SPEC.type_id);
        assert_eq!(BLUR_KSPEC.for_impl_version, blur::SPEC.impl_version);
        assert_eq!(NOISE_KERNEL.spec().type_id, "trial.noise");
        assert_eq!(BLUR_KERNEL.spec().type_id, "trial.blur");
    }

    #[test]
    fn uniform_and_table_sizes() {
        // the uniform blocks have the sizes the WGSL structs have
        let np = NoiseParams {
            seed: 1,
            period: 1000.0,
            amplitude: 10.0,
            octaves: 2,
        };
        assert_eq!(noise_uniforms(&np, 3, 4).len(), 48);
        assert_eq!(table_words(&np, -2, 5, 10.0).len(), 2 * 5 * 3);
        // the octave count and the dimensions sit where the WGSL struct has them
        let u = noise_uniforms(&np, 3, 4);
        assert_eq!(u[8..12], 2u32.to_le_bytes());
        assert_eq!(u[36..40], 3u32.to_le_bytes());
        assert_eq!(u[40..44], 4u32.to_le_bytes());
        let r = Region::on_grid(10.0, 0, 0, 4, 4);
        assert_eq!(r.expand_px(2).w, 8);
    }

    #[test]
    fn attach_gpu_attaches_both_kernels() {
        // without node information: both attached
        let mut k = GpuRegistry::new();
        attach_gpu(&mut k);
        assert_eq!(k.len(), 2);
        assert!(k.lookup("trial.noise").is_some());
        assert!(k.lookup("trial.blur").is_some());
        // against the trial pack's nodes: both attached, no problem
        let mut reg = Registry::new();
        crate::register(&mut reg);
        let mut k = GpuRegistry::for_nodes(&reg);
        attach_gpu(&mut k);
        assert_eq!(k.len(), 2, "{:?}", k.problems());
        assert!(k.problems().is_empty(), "{:?}", k.problems());
        // against a registry without the nodes: refused, with a reason
        let mut k = GpuRegistry::for_nodes(&Registry::new());
        attach_gpu(&mut k);
        assert!(k.is_empty());
        assert_eq!(k.problems().len(), 2);
    }
}
