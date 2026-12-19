//! GPU kernel of `basic.blur` (pack basic, plan 3.1 and 2.10). Owner GP4a.
//!
//! The WGSL (`shaders/blur.wgsl`) is the separable Gaussian of `terrane_core::ops::blur` (E2)
//! in two passes:
//!
//! - **The same taps.** The host builds the tap table with `ops::blur::gauss_taps(sigma / px)`,
//!   the one table the CPU uses, and uploads it as f32 bits (no decimal literal, no `exp` on the
//!   GPU). The radius is the table's (`ceil(3 sigma)` pixels).
//! - **The same order.** Each pass computes `acc = w[0] * x[0]`, then
//!   `acc += w[i] * (x[-i] + x[+i])` for `i = 1..=radius`, the CPU's order. The horizontal pass
//!   runs first, over the output columns and the output rows grown by the radius; the vertical
//!   pass then runs over the output region.
//! - **The same edges.** Source pixels outside the source field repeat the nearest edge pixel
//!   (clamped indices). When the source covers the output grown by the halo (what the engine
//!   gives a Halo node) no edge is repeated, so GPU tiles equal the GPU whole bit for bit.
//!
//! The results are not always bit-equal to the CPU (a GPU may fuse a multiply and an add), but
//! within [`GpuTol::SMOOTH`] (2e-5 of the world height range) of it.
//!
//! # What runs on the CPU instead
//!
//! - Settings the CPU itself refuses ([`BlurKernel::supports`] is false; the CPU reports the
//!   error).
//! - v1 blurs one channel, like the node (it reads channel 0 of its input). A colour field on
//!   the input is reduced to channel 0 on the host before the upload, so only one channel goes
//!   to the GPU. A job whose buffers do not fit the adapter's binding limit runs on the CPU
//!   (the planner's buffer check; an upload that still fails ends the attempt and the node
//!   falls back to the CPU with one notice).
//! - A halo above 512 pixels: the engine runs the node on a coarser grid (plan 2.3, Halo); the
//!   kernel runs there like on any other grid.
//!
//! # Speed (estimates)
//!
//! All figures are **estimates**: lavapipe (software Vulkan, 2 LLVM threads) on a shared
//! 4-core machine without a hardware GPU, 1024 x 1024 px at 4 m, upload and readback included,
//! one run after the pipelines were compiled (`speed_table` in `tests/blur_parity.rs`). The CPU
//! column is `ops::blur::gaussian` in the test process's pool (4 threads). lavapipe runs the
//! shader on the same CPU cores, so it is slower than the CPU path here; these figures say
//! nothing about GPU speed. Plan 2.10 expects 2-6x over the CPU at 2K and above on a discrete
//! GPU (also an estimate, not measured).
//!
//! | Sigma | lavapipe ns/px (estimate) | CPU ns/px, 4 threads (estimate) |
//! |---|---:|---:|
//! | 4 px | about 55 | about 5 |
//! | 16 px | about 175 | about 7 |
//! | 64 px | about 710 | about 25 |
//!
//! A 4096 px request of noise into blur in 2048 px tiles with both kernels forced took about
//! 2.1 s on lavapipe against 1.3 s on the CPU (estimate).
//!
//! The static cost rule sends jobs of at least 1024 x 1024 px (`MIN_PX_FILTER`) to the GPU
//! until GP2's calibration measures the real costs.

use terrane_core::ctx::{EvalCtx, LevelInfo, Quality};
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    GpuBind, GpuCaps, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuOutput, GpuTol, MIN_PX_FILTER,
    TolScale,
};
use terrane_core::gpu::wgsl;
use terrane_core::ops::blur::{GaussTaps, gauss_taps};
use terrane_core::params::Params;
use terrane_core::region::Region;

/// The WGSL of the kernel (joined after `COMMON`).
pub const BLUR_WGSL: &str = include_str!("../shaders/blur.wgsl");
/// Entry of the horizontal pass.
pub const ENTRY_H: &str = "horizontal";
/// Entry of the vertical pass.
pub const ENTRY_V: &str = "vertical";
/// Program id of the horizontal pass (names the cached pipeline).
pub const PROGRAM_H: &str = "basic.blur.h";
/// Program id of the vertical pass.
pub const PROGRAM_V: &str = "basic.blur.v";
/// Bytes of the uniform block (`BlurUniforms` in the WGSL).
pub const UNIFORM_BYTES: usize = 32;

static HEIGHT_OUT: &[GpuOutput] = &[GpuOutput {
    id: "height",
    scale: TolScale::HeightRange,
    tol: GpuTol::SMOOTH,
}];

/// The kernel spec of `basic.blur`: impl_version 1 of the node, kernel version 1, one scratch
/// layer (the result of the horizontal pass).
pub static BLUR_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: HEIGHT_OUT,
    min_px: MIN_PX_FILTER,
    scratch_layers: 1,
    ..GpuKernelSpec::new("basic.blur", 1, 1)
};

/// The radius (sigma) in metres, checked like the node (`terrane_pack_basic::blur::radius_m`).
pub fn radius_m(p: &Params) -> Option<f64> {
    let s = p.float("radius").ok()?;
    (s.is_finite() && s >= 0.0).then_some(s)
}

/// The uniform block of the two passes for a source on `src` and an output on `out`.
pub fn uniforms(src: &Region, out: &Region, radius: u32) -> Result<[u8; UNIFORM_BYTES], GpuError> {
    let [sx, sy] = src.world_px();
    let [ox, oy] = out.world_px();
    let off = |v: i64| i32::try_from(v).map_err(|_| invalid("blur: offset out of range"));
    let off_x = off(ox - sx)?;
    let off_y = off(oy - sy - i64::from(radius))?;
    let words: [u32; 8] = [
        src.w,
        src.h,
        out.w,
        radius,
        off_x as u32,
        off_y as u32,
        0,
        0,
    ];
    let mut b = [0u8; UNIFORM_BYTES];
    for (c, w) in b.chunks_exact_mut(4).zip(words) {
        c.copy_from_slice(&w.to_le_bytes());
    }
    Ok(b)
}

/// The tap table as words for the upload (f32 bits of `taps.weights`).
pub fn tap_words(taps: &GaussTaps) -> Vec<u32> {
    taps.weights.iter().map(|w| w.to_bits()).collect()
}

/// The one-channel kind of a field's kind (as the node's `channel0`: Height, Mask and Scalar
/// stay, others become Scalar).
fn kind_single(k: FieldKind) -> FieldKind {
    match k {
        FieldKind::Height | FieldKind::Mask | FieldKind::Scalar => k,
        _ => FieldKind::Scalar,
    }
}

fn channel0(f: &Field) -> Field {
    let c = f.channels as usize;
    let mut o = Field::new(kind_single(f.kind), f.region).with_unit(f.unit);
    for (d, s) in o.data_mut().iter_mut().zip(f.data().chunks_exact(c.max(1))) {
        *d = s[0];
    }
    o
}

fn invalid(e: impl std::fmt::Display) -> GpuError {
    GpuError::Validation(e.to_string())
}

/// The Gaussian blur of channel 0 of `src` by `sigma_m` metres on `out`, on the GPU: two
/// dispatches, then the readback of `out`. The result has the one-channel kind and the unit of
/// `src`, like `ops::blur::gaussian` of channel 0.
pub fn render(
    gx: &mut dyn GpuCtx,
    src: &Field,
    out: Region,
    sigma_m: f64,
) -> Result<Field, GpuError> {
    if src.region.is_empty() || out.is_empty() {
        return Err(invalid("blur: empty region"));
    }
    if !src.region.same_grid(&out) {
        return Err(invalid("blur: the source is not on the output grid"));
    }
    let taps = gauss_taps(sigma_m / out.px);
    let one;
    let src = if src.channels == 1 {
        src
    } else {
        let mut made = None;
        gx.cpu(&mut || made = Some(channel0(src)));
        one = made.ok_or_else(|| invalid("blur: channel 0 not made"))?;
        &one
    };
    let u = uniforms(&src.region, &out, taps.radius)?;
    let mid_h = out
        .h
        .checked_add(2 * taps.radius)
        .ok_or_else(|| invalid("blur: radius too large"))?;
    let tb = gx.upload_raw(&tap_words(&taps))?;
    let sb = gx.upload(src)?;
    let mb = gx.alloc(out.w, mid_h, 1)?;
    let ob = gx.alloc(out.w, out.h, 1)?;
    let binds = [
        GpuBind::read(tb),
        GpuBind::read(sb),
        GpuBind::read_write(mb),
        GpuBind::read_write(ob),
    ];
    let h = gx.program(PROGRAM_H, &[wgsl::COMMON, BLUR_WGSL], ENTRY_H)?;
    gx.dispatch_rows(h, &binds, &u, [out.w, mid_h])?;
    let v = gx.program(PROGRAM_V, &[wgsl::COMMON, BLUR_WGSL], ENTRY_V)?;
    gx.dispatch_rows(v, &binds, &u, [out.w, out.h])?;
    Ok(gx
        .readback(ob, kind_single(src.kind), out)?
        .with_unit(src.unit))
}

/// The GPU kernel of `basic.blur` (Halo filter).
pub struct BlurKernel;

impl GpuKernel for BlurKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        &BLUR_KSPEC
    }

    /// False for settings the CPU refuses (module docs).
    fn supports(&self, p: &Params, _q: Quality, _l: LevelInfo, _c: &GpuCaps) -> bool {
        radius_m(p).is_some()
    }

    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let sigma = radius_m(ctx.p()).ok_or_else(|| invalid("blur: bad radius"))?;
        let f = {
            let src = ctx
                .field("height")
                .ok_or_else(|| invalid("blur: no input `height`"))?;
            render(gx, src, r, sigma)?
        };
        ctx.set("height", f.with_unit(Unit::Metres));
        Ok(())
    }
}

/// The one instance of [`BlurKernel`].
pub static BLUR_KERNEL: BlurKernel = BlurKernel;

/// Attaches the kernel of `basic.blur`.
pub(crate) fn attach(reg: &mut GpuRegistry) {
    reg.attach(&BLUR_KERNEL);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::gpu::types::AdapterKind;
    use terrane_core::params::ParamValue;

    fn params(r: f64) -> Params {
        Params::defaults(terrane_pack_basic::blur::SPEC.params).with("radius", ParamValue::Float(r))
    }

    fn caps() -> GpuCaps {
        GpuCaps::portable("test", AdapterKind::Software)
    }

    #[test]
    fn spec_is_valid_and_matches_the_node() {
        assert!(BLUR_KSPEC.problems().is_empty());
        assert_eq!(BLUR_KERNEL.spec().type_id, "basic.blur");
        assert!(BLUR_KSPEC.produces("height"));
        let n = &terrane_pack_basic::blur::SPEC;
        assert_eq!(BLUR_KSPEC.type_id, n.type_id);
        assert_eq!(BLUR_KSPEC.for_impl_version, n.impl_version);
        for o in BLUR_KSPEC.outputs {
            assert!(n.outputs.iter().any(|no| no.id == o.id), "{}", o.id);
        }
    }

    #[test]
    fn wgsl_uses_no_transcendental_and_matches_the_uniforms() {
        let code: String = BLUR_WGSL
            .lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        for bad in ["sin(", "cos(", "f64", "exp(", "pow(", "tan(", "log("] {
            assert!(!code.contains(bad), "{bad}");
        }
        // 8 four-byte members in BlurUniforms
        let members = code
            .split("struct BlurUniforms {")
            .nth(1)
            .and_then(|s| s.split("};").next())
            .unwrap()
            .matches(':')
            .count();
        assert_eq!(members * 4, UNIFORM_BYTES);
        assert!(code.contains(&format!("fn {ENTRY_H}(")));
        assert!(code.contains(&format!("fn {ENTRY_V}(")));
    }

    #[test]
    fn radius_is_checked_like_the_node() {
        use terrane_pack_basic::blur as n;
        let (q, l, c) = (Quality::Preview, LevelInfo::FINAL, caps());
        for r in [0.0, 1.0, 100.0, 50_000.0, -1.0, f64::NAN, f64::INFINITY] {
            let p = params(r);
            assert_eq!(radius_m(&p), n::radius_m(&p).ok(), "{r}");
            assert_eq!(BLUR_KERNEL.supports(&p, q, l, &c), n::radius_m(&p).is_ok());
        }
        assert!(BLUR_KERNEL.supports(&Params::defaults(n::SPEC.params), q, l, &c));
    }

    #[test]
    fn uniform_layout() {
        let src = Region::on_grid(2.0, -30, 40, 100, 80);
        let out = Region::on_grid(2.0, -21, 49, 82, 62);
        let u = uniforms(&src, &out, 9).unwrap();
        let w = |i: usize| u32::from_le_bytes(u[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!([w(0), w(1), w(2), w(3)], [100, 80, 82, 9]);
        assert_eq!(w(4) as i32, 9);
        assert_eq!(w(5) as i32, 0);
        // an output outside the source gives negative offsets (edge pixels repeat)
        let u = uniforms(&out, &src, 3).unwrap();
        let w = |i: usize| u32::from_le_bytes(u[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(w(4) as i32, -9);
        assert_eq!(w(5) as i32, -12);
        // offsets beyond i32 are refused
        let far = Region::on_grid(2.0, 1 << 40, 0, 4, 4);
        assert!(uniforms(&src, &far, 0).is_err());
    }

    #[test]
    fn taps_are_the_cpu_table() {
        for s in [0.0, 0.4, 1.0, 3.0, 17.5, 48.0] {
            let t = gauss_taps(s);
            let w = tap_words(&t);
            assert_eq!(w.len(), t.radius as usize + 1);
            for (a, b) in w.iter().zip(&t.weights) {
                assert_eq!(f32::from_bits(*a).to_bits(), b.to_bits());
            }
        }
    }

    #[test]
    fn channel0_keeps_the_first_channel() {
        let r = Region::on_grid(1.0, 0, 0, 3, 2);
        let mut f = Field::with_channels(FieldKind::Color, r, 4);
        for y in 0..2 {
            for x in 0..3 {
                for c in 0..4 {
                    f.set(x, y, c, (x * 10 + y * 100 + u32::from(c)) as f32);
                }
            }
        }
        let o = channel0(&f);
        assert_eq!(o.channels, 1);
        assert_eq!(o.kind, FieldKind::Scalar);
        assert_eq!(o.get(2, 1, 0), Some(120.0));
        assert_eq!(kind_single(FieldKind::Height), FieldKind::Height);
        assert_eq!(kind_single(FieldKind::Mask), FieldKind::Mask);
    }
}
