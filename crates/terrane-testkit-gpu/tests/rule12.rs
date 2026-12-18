//! GP1c definition of done on the shared device (lavapipe here): rule 12 passes for two good
//! sample kernels (a Pointwise source and a maskable Pointwise filter that uploads its input),
//! and catches each deliberately broken sample kernel:
//!
//! - a wrong constant (`CpuParity`),
//! - a tile-local coordinate (`CpuParity`, `TiledWhole`),
//! - an output set before a readback that fails (`Faults`),
//! - a silent CPU fallback inside the GPU job (`RanOnGpu`), and a kernel that declines every
//!   request so the node silently stays on the CPU (`RanOnGpu`),
//! - a stale kernel (`Stale`: warning in the quick tier, failure in the full tier).
//!
//! A fault at tile 5 of a 16-tile request (`TiledFault`) leaves no GPU-tagged entry and no node
//! with two backends. Run (one process, one device):
//!
//! `tools/agent-env.sh GP1c gpu -- cargo test -p terrane-testkit-gpu -- --test-threads=1 --nocapture`
//!
//! Owner: GP1c.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Instant;
use terrane_core::ctx::{EvalCtx, LevelInfo, Quality};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{
    GpuBind, GpuCaps, GpuCtx, GpuError, GpuKernel, GpuKernelSpec, GpuOutput, GpuTol, TolScale,
};
use terrane_core::gpu::wgsl;
use terrane_core::node::Node;
use terrane_core::ops::hash::{cell_words, hash, to_unit, u64_words};
use terrane_core::params::Params;
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};
use terrane_testkit::cfg::Tier;
use terrane_testkit_gpu::parity::{Check, GpuChecker, KernelReport, Outcome, check_gpu_kernels};
use terrane_testkit_gpu::runner;

// ---------------------------------------------------------------------------------------------
// Sample nodes
// ---------------------------------------------------------------------------------------------

/// Pointwise source: `to_unit(hash(seed, 0, ix, iy, 0)) * 100` on world pixel cells.
static NOISE: NodeSpec = NodeSpec {
    impl_version: 2,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("gp1c.noise", "Sample Noise", "test")
};

/// Pointwise filter: `a + to_unit(hash(seed, 1, ix, iy, 0)) * 10`, maskable.
static LIFT: NodeSpec = NodeSpec {
    impl_version: 1,
    inputs: &[InputSpec::new("a", "Input", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    primary: Some(("a", "height")),
    maskable: true,
    ..NodeSpec::new("gp1c.lift", "Sample Lift", "test")
};

fn noise_value(seed: u64, ix: i64, iy: i64) -> f32 {
    to_unit(hash(seed, 0, ix, iy, 0)) * 100.0
}

fn lift_value(seed: u64, ix: i64, iy: i64) -> f32 {
    to_unit(hash(seed, 1, ix, iy, 0)) * 10.0
}

struct Noise;
impl Node for Noise {
    fn spec(&self) -> &'static NodeSpec {
        &NOISE
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let [ox, oy] = ctx.world_px();
        let seed = ctx.seed();
        ctx.set(
            "height",
            Field::from_fn(FieldKind::Height, r, |x, y, _| {
                noise_value(seed, ox + i64::from(x), oy + i64::from(y))
            }),
        );
        Ok(())
    }
}

struct Lift;
impl Node for Lift {
    fn spec(&self) -> &'static NodeSpec {
        &LIFT
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let [ox, oy] = ctx.world_px();
        let seed = ctx.seed();
        let a = ctx
            .field("a")
            .ok_or_else(|| NodeError::MissingInput("a".into()))?
            .crop(&r)?;
        let mut out = Field::new(FieldKind::Height, r);
        for y in 0..r.h {
            for x in 0..r.w {
                let i = a.index(x, y);
                out.data_mut()[i] =
                    a.data()[i] + lift_value(seed, ox + i64::from(x), oy + i64::from(y));
            }
        }
        ctx.set("height", out);
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Kernels
// ---------------------------------------------------------------------------------------------

const NOISE_WGSL: &str = r#"
struct NoiseUniforms {
    origin_x: vec2<u32>,
    origin_y: vec2<u32>,
    seed: vec2<u32>,
    scale: f32,
    pad: u32,
};
@group(0) @binding(1) var<uniform> u: NoiseUniforms;
@group(0) @binding(2) var<storage, read_write> out_height: array<f32>;

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let ix = cell_add(u.origin_x, cell_from_u32(p.x));
    let iy = cell_add(u.origin_y, cell_from_u32(p.y));
    let h = terrane_hash(u.seed, 0u, ix, iy, 0u);
    out_height[terrane_index(p, terrane_strip.grid.x, 1u, 0u)] = terrane_to_unit(h) * u.scale;
}
"#;

const LIFT_WGSL: &str = r#"
struct LiftUniforms {
    origin_x: vec2<u32>,
    origin_y: vec2<u32>,
    seed: vec2<u32>,
    scale: f32,
    pad: u32,
};
@group(0) @binding(1) var<uniform> u: LiftUniforms;
@group(0) @binding(2) var<storage, read> a: array<f32>;
@group(0) @binding(3) var<storage, read_write> out_height: array<f32>;

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let ix = cell_add(u.origin_x, cell_from_u32(p.x));
    let iy = cell_add(u.origin_y, cell_from_u32(p.y));
    let h = terrane_hash(u.seed, 1u, ix, iy, 0u);
    let i = terrane_index(p, terrane_strip.grid.x, 1u, 0u);
    out_height[i] = a[i] + terrane_to_unit(h) * u.scale;
}
"#;

/// The uniforms of both kernels: origin cells, seed, scale.
fn uniforms(origin: [i64; 2], seed: u64, scale: f32) -> Vec<u8> {
    let mut b = Vec::new();
    for w in [
        cell_words(origin[0]),
        cell_words(origin[1]),
        u64_words(seed),
    ] {
        b.extend_from_slice(&w[0].to_le_bytes());
        b.extend_from_slice(&w[1].to_le_bytes());
    }
    b.extend_from_slice(&scale.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b
}

static HEIGHT_OUT: &[GpuOutput] = &[GpuOutput {
    id: "height",
    scale: TolScale::HeightRange,
    tol: GpuTol::SMOOTH,
}];

/// How a noise kernel is (deliberately) built.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Flavour {
    Good,
    WrongConstant,
    TileLocal,
    SetBeforeReadback,
    SilentFallback,
    Declines,
}

struct NoiseKernel {
    spec: &'static GpuKernelSpec,
    flavour: Flavour,
}

impl GpuKernel for NoiseKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        self.spec
    }
    fn supports(&self, _p: &Params, _q: Quality, _l: LevelInfo, _c: &GpuCaps) -> bool {
        self.flavour != Flavour::Declines
    }
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let origin = match self.flavour {
            // Bug: pixel indices of the tile instead of world cells.
            Flavour::TileLocal => [0, 0],
            _ => ctx.world_px(),
        };
        let scale = match self.flavour {
            // Bug: 100.1 instead of 100.
            Flavour::WrongConstant => 100.1,
            _ => 100.0,
        };
        let seed = ctx.seed();
        let b = gx.alloc(r.w, r.h, 1)?;
        if self.flavour == Flavour::SilentFallback {
            // Bug: a GPU error is swallowed and the CPU result returned as the GPU result.
            let gpu = gx
                .program("gp1c.noise_broken", &["this is not WGSL"], "main")
                .and_then(|p| {
                    gx.dispatch_rows(
                        p,
                        &[GpuBind::read_write(b)],
                        &uniforms(origin, seed, scale),
                        [r.w, r.h],
                    )
                });
            if gpu.is_err() {
                let [ox, oy] = ctx.world_px();
                ctx.set(
                    "height",
                    Field::from_fn(FieldKind::Height, r, |x, y, _| {
                        noise_value(seed, ox + i64::from(x), oy + i64::from(y))
                    }),
                );
                return Ok(());
            }
        }
        let p = gx.program(
            "gp1c.noise",
            &[wgsl::COMMON, wgsl::CELL, wgsl::HASH, NOISE_WGSL],
            "main",
        )?;
        gx.dispatch_rows(
            p,
            &[GpuBind::read_write(b)],
            &uniforms(origin, seed, scale),
            [r.w, r.h],
        )?;
        if self.flavour == Flavour::SetBeforeReadback {
            // Bug: a placeholder output is set first and kept when the readback fails.
            ctx.set("height", Field::filled(FieldKind::Height, r, 0.0));
            if let Ok(f) = gx.readback(b, FieldKind::Height, r) {
                ctx.set("height", f);
            }
            return Ok(());
        }
        let f = gx.readback(b, FieldKind::Height, r)?;
        ctx.set("height", f);
        Ok(())
    }
}

struct LiftKernel;
impl GpuKernel for LiftKernel {
    fn spec(&self) -> &'static GpuKernelSpec {
        &LIFT_KSPEC
    }
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
        let r = ctx.region();
        let a = ctx
            .field("a")
            .ok_or_else(|| GpuError::Validation("no input a".into()))?
            .crop(&r)
            .map_err(|e| GpuError::Validation(e.to_string()))?;
        let ab = gx.upload(&a)?;
        let ob = gx.alloc(r.w, r.h, 1)?;
        let p = gx.program(
            "gp1c.lift",
            &[wgsl::COMMON, wgsl::CELL, wgsl::HASH, LIFT_WGSL],
            "main",
        )?;
        gx.dispatch_rows(
            p,
            &[GpuBind::read(ab), GpuBind::read_write(ob)],
            &uniforms(ctx.world_px(), ctx.seed(), 10.0),
            [r.w, r.h],
        )?;
        let f = gx.readback(ob, FieldKind::Height, r)?;
        ctx.set("height", f);
        Ok(())
    }
}

static NOISE_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: HEIGHT_OUT,
    min_px: 64,
    ..GpuKernelSpec::new("gp1c.noise", 2, 1)
};
static NOISE_KSPEC_STALE: GpuKernelSpec = GpuKernelSpec {
    for_impl_version: 1,
    ..NOISE_KSPEC
};
static LIFT_KSPEC: GpuKernelSpec = GpuKernelSpec {
    outputs: HEIGHT_OUT,
    min_px: 64,
    ..GpuKernelSpec::new("gp1c.lift", 1, 1)
};

static GOOD_NOISE: NoiseKernel = NoiseKernel {
    spec: &NOISE_KSPEC,
    flavour: Flavour::Good,
};
static STALE_NOISE: NoiseKernel = NoiseKernel {
    spec: &NOISE_KSPEC_STALE,
    flavour: Flavour::Good,
};
static LIFT_KERNEL: LiftKernel = LiftKernel;

fn broken(flavour: Flavour) -> &'static NoiseKernel {
    Box::leak(Box::new(NoiseKernel {
        spec: &NOISE_KSPEC,
        flavour,
    }))
}

fn check(kernel: &'static dyn GpuKernel, node: Arc<dyn Node>, only: &[Check]) -> KernelReport {
    let t = Instant::now();
    let r = GpuChecker::new(node, kernel).only(only).run();
    println!("{}({:.1} s)", r.summary(), t.elapsed().as_secs_f64());
    r
}

fn assert_caught(r: &KernelReport, by: Check) {
    assert!(r.failed(by), "expected {by:?} to fail:\n{}", r.summary());
}

fn assert_passes(r: &KernelReport, checks: &[Check]) {
    for c in checks {
        assert!(r.passed(*c), "expected {c:?} to pass:\n{}", r.summary());
    }
}

// ---------------------------------------------------------------------------------------------
// The device and the good samples
// ---------------------------------------------------------------------------------------------

#[test]
fn shared_device_runs_the_wgsl_hash_selftest() {
    let _g = runner::serial();
    let Some(e) = runner::device() else { return };
    runner::hash_selftest(e.as_ref()).unwrap();
    for p in runner::env_problems() {
        println!("environment note: {p}");
    }
}

#[test]
fn good_sample_kernels_pass_every_check() {
    if runner::device().is_none() {
        return;
    }
    for (node, kernel) in [
        (
            Arc::new(Noise) as Arc<dyn Node>,
            &GOOD_NOISE as &'static dyn GpuKernel,
        ),
        (Arc::new(Lift), &LIFT_KERNEL),
    ] {
        let r = check(kernel, node, &Check::ALL);
        assert!(r.is_ok(), "{}", r.summary());
        for c in Check::ALL {
            assert!(r.passed(c), "{c:?} did not pass:\n{}", r.summary());
        }
    }
}

#[test]
fn fault_at_tile_5_of_16_leaves_no_gpu_entry_and_no_mixed_layer() {
    if runner::device().is_none() {
        return;
    }
    // The check runs two faults (out of memory in the first dispatch and a device loss after
    // the job, both at GPU job 5 of a 16-tile forced-tiled request) and asserts: CPU bits of
    // the same tiled request, one notice, none of the 16 GPU-tagged tile keys of the node left
    // in the cache, one backend per node in the last attempt and the CPU for the node.
    for (node, kernel) in [
        (
            Arc::new(Noise) as Arc<dyn Node>,
            &GOOD_NOISE as &'static dyn GpuKernel,
        ),
        (Arc::new(Lift), &LIFT_KERNEL),
    ] {
        let r = check(kernel, node, &[Check::TiledFault]);
        assert_passes(&r, &[Check::TiledFault]);
        let notes = &r
            .results
            .iter()
            .find(|c| c.check == Check::TiledFault)
            .unwrap()
            .notes;
        assert_eq!(notes.len(), 2, "{notes:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// Broken samples
// ---------------------------------------------------------------------------------------------

#[test]
fn a_wrong_constant_is_caught_by_cpu_parity() {
    if runner::device().is_none() {
        return;
    }
    let r = check(
        broken(Flavour::WrongConstant),
        Arc::new(Noise),
        &[Check::RanOnGpu, Check::CpuParity, Check::TiledWhole],
    );
    assert_caught(&r, Check::CpuParity);
    // It runs on the GPU and is seamless: only the comparison with the CPU finds it.
    assert_passes(&r, &[Check::RanOnGpu, Check::TiledWhole]);
}

#[test]
fn a_tile_local_coordinate_is_caught_by_parity_and_tiling() {
    if runner::device().is_none() {
        return;
    }
    let r = check(
        broken(Flavour::TileLocal),
        Arc::new(Noise),
        &[
            Check::RanOnGpu,
            Check::CpuParity,
            Check::TiledWhole,
            Check::SecondRun,
        ],
    );
    assert_caught(&r, Check::CpuParity);
    assert_caught(&r, Check::TiledWhole);
    assert_passes(&r, &[Check::RanOnGpu, Check::SecondRun]);
}

#[test]
fn an_output_set_before_a_failing_readback_is_caught_by_fault_injection() {
    if runner::device().is_none() {
        return;
    }
    let r = check(
        broken(Flavour::SetBeforeReadback),
        Arc::new(Noise),
        &[
            Check::RanOnGpu,
            Check::CpuParity,
            Check::TiledWhole,
            Check::Faults,
        ],
    );
    assert_caught(&r, Check::Faults);
    // Without a fault the kernel is right.
    assert_passes(&r, &[Check::RanOnGpu, Check::CpuParity, Check::TiledWhole]);
    let Some(Outcome::Fail(msg)) = r.outcome(Check::Faults) else {
        unreachable!()
    };
    assert!(msg.contains("readback 1"), "{msg}");
}

#[test]
fn a_silent_fallback_is_caught_by_the_ran_on_gpu_assertion() {
    if runner::device().is_none() {
        return;
    }
    // The fallback gives exactly the CPU bits, so parity alone would pass.
    let r = check(
        broken(Flavour::SilentFallback),
        Arc::new(Noise),
        &[Check::RanOnGpu],
    );
    assert_caught(&r, Check::RanOnGpu);
    let Some(Outcome::Fail(msg)) = r.outcome(Check::RanOnGpu) else {
        unreachable!()
    };
    assert!(
        msg.contains("did not compute its result on the GPU"),
        "{msg}"
    );
    // A kernel that declines every request leaves the node on the CPU without a word.
    let r = check(
        broken(Flavour::Declines),
        Arc::new(Noise),
        &[Check::RanOnGpu],
    );
    assert_caught(&r, Check::RanOnGpu);
    let Some(Outcome::Fail(msg)) = r.outcome(Check::RanOnGpu) else {
        unreachable!()
    };
    assert!(msg.contains("did not run on the GPU"), "{msg}");
}

#[test]
fn a_stale_kernel_warns_in_quick_and_fails_in_full() {
    if runner::device().is_none() {
        return;
    }
    let quick = GpuChecker::new(Arc::new(Noise), &STALE_NOISE)
        .only(&[Check::CpuParity])
        .run();
    assert!(matches!(
        quick.outcome(Check::Stale),
        Some(Outcome::Warn(_))
    ));
    assert!(matches!(
        quick.outcome(Check::CpuParity),
        Some(Outcome::Skip(_))
    ));
    assert!(quick.is_ok());
    let full = GpuChecker::new(Arc::new(Noise), &STALE_NOISE)
        .tier(Tier::Full)
        .only(&[])
        .run();
    assert!(full.failed(Check::Stale), "{}", full.summary());
}

// ---------------------------------------------------------------------------------------------
// check_gpu_kernels
// ---------------------------------------------------------------------------------------------

fn register(r: &mut Registry) {
    r.add(Noise);
    r.add(Lift);
}

#[test]
fn check_gpu_kernels_runs_every_attached_kernel() {
    if runner::device().is_none() {
        return;
    }
    let t = Instant::now();
    let rep = check_gpu_kernels(
        register,
        |k: &mut GpuRegistry| {
            k.attach(&GOOD_NOISE);
            k.attach(&LIFT_KERNEL);
        },
        Tier::Quick,
    );
    println!("{}({:.1} s)", rep.summary(), t.elapsed().as_secs_f64());
    rep.assert_ok();
    assert_eq!(rep.kernels.len(), 2);
    // A stale kernel in the set: warning (quick), failure (full).
    let attach_stale = |k: &mut GpuRegistry| k.attach(&STALE_NOISE);
    let quick = check_gpu_kernels(register, attach_stale, Tier::Quick);
    assert!(quick.is_ok(), "{}", quick.summary());
    assert!(matches!(
        quick.kernels[0].outcome(Check::Stale),
        Some(Outcome::Warn(_))
    ));
    let full = check_gpu_kernels(register, attach_stale, Tier::Full);
    assert!(!full.is_ok());
}
