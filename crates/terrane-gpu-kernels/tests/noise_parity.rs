//! GP3: the GPU kernel of `basic.noise` against the CPU reference of pack basic, on the shared
//! test device (lavapipe here). Run (one process, one device):
//!
//! `tools/agent-env.sh GP3 gpu -- cargo test -p terrane-gpu-kernels --test noise_parity -- --test-threads=1`
//!
//! - `rule_12`: every check of rule 12 (terrane-testkit-gpu) for the kernel, tier from
//!   `TERRANE_TIER`;
//! - `every_setting_matches_the_cpu`: every kind, basis and cell value, with and without warp,
//!   strict GPU against the CPU within `GpuTol::SMOOTH` (2e-5 of the height range);
//! - `far_corner_of_a_256k_grid`: finite, within tolerance and without banding;
//! - `gpu_tiles_equal_gpu_whole`: bit-equal for every setting;
//! - `a_4096_request_in_2048_tiles_has_no_seam`: forced GPU, forced tiles;
//! - `stale_kernel_is_refused`: the stale-kernel check covers the node.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Instant;
use terrane_core::ctx::{EvalCtx, LevelInfo, Quality};
use terrane_core::data::Data;
use terrane_core::error::NodeError;
use terrane_core::eval::backend::BackendTag;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, DEFAULT_CONTEXT_RES, EvalOpts};
use terrane_core::eval::tiled::{self, TiledOpts};
use terrane_core::field::Field;
use terrane_core::gpu::cost::StaticCost;
use terrane_core::gpu::registry::{AttachError, GpuRegistry};
use terrane_core::gpu::types::{ComputePolicy, GpuKernel, GpuSetup, GpuTol, SelfTest};
use terrane_core::graph::{GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_core::world::WorldInfo;
use terrane_gpu_kernels::noise::{NOISE_KERNEL, NOISE_KSPEC};
use terrane_pack_basic::noise as basic_noise;
use terrane_testkit::cfg::{GRID_256K, Tier, far_corner_region};
use terrane_testkit_gpu::faulty::FaultyExecutor;
use terrane_testkit_gpu::parity::{Check, check_gpu_kernels};
use terrane_testkit_gpu::runner;

// ---- harness --------------------------------------------------------------------------------

fn attach_noise(k: &mut GpuRegistry) {
    k.attach(&NOISE_KERNEL);
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    Arc::new(r)
}

fn engine() -> ParallelExecutor {
    ParallelExecutor::new(Arc::new(Engine::new(registry(), Budget::new(4 << 30))))
}

fn graph(p: &Params) -> (GraphSnapshot, NodeId) {
    let mut g = GraphDoc::new();
    let mut d = NodeDoc::new("basic.noise");
    d.params = p.clone();
    let id = g.add_node(d);
    (GraphSnapshot::new(g, 0), id)
}

fn base_opts() -> EvalOpts {
    EvalOpts {
        world: WorldInfo::default(),
        threads: runner::eval_threads(),
        ..EvalOpts::build(DEFAULT_CONTEXT_RES)
    }
}

/// A strict, GPU-preferred setup on a fresh wrapper of the shared device.
fn gpu_setup(exec: &Arc<terrane_gpu::executor::WgpuExecutor>) -> (Arc<FaultyExecutor>, EvalOpts) {
    gpu_setup_with(exec, &NOISE_KERNEL)
}

fn gpu_setup_with(
    exec: &Arc<terrane_gpu::executor::WgpuExecutor>,
    kernel: &'static dyn GpuKernel,
) -> (Arc<FaultyExecutor>, EvalOpts) {
    let mut k = GpuRegistry::for_nodes(&registry());
    k.attach(kernel);
    assert!(k.problems().is_empty(), "{:?}", k.problems());
    let fx = Arc::new(FaultyExecutor::new(exec.clone()).with_selftest(SelfTest::Passed));
    let setup = GpuSetup::new(
        fx.clone(),
        Arc::new(k),
        ComputePolicy::GpuPreferred,
        Arc::new(StaticCost),
    )
    .with_strict(true);
    (
        fx,
        EvalOpts {
            compute: Some(setup),
            ..base_opts()
        },
    )
}

fn field(d: Data) -> Arc<Field> {
    d.as_field().cloned().unwrap()
}

fn cpu(p: &Params, r: Region) -> Arc<Field> {
    let (g, id) = graph(p);
    let out = engine().evaluate(
        &g,
        &PortRef::new(id, "height"),
        r,
        &base_opts(),
        &CancelToken::new(),
    );
    field(out.result.unwrap())
}

/// A strict GPU run that must have run on the GPU (GPU-tagged, jobs with dispatches and
/// readbacks, no notice).
fn gpu(exec: &Arc<terrane_gpu::executor::WgpuExecutor>, p: &Params, r: Region) -> Arc<Field> {
    gpu_with(exec, &NOISE_KERNEL, p, r)
}

fn gpu_with(
    exec: &Arc<terrane_gpu::executor::WgpuExecutor>,
    kernel: &'static dyn GpuKernel,
    p: &Params,
    r: Region,
) -> Arc<Field> {
    let (g, id) = graph(p);
    let (fx, o) = gpu_setup_with(exec, kernel);
    let out = engine().evaluate(&g, &PortRef::new(id, "height"), r, &o, &CancelToken::new());
    let tags = out.exec.backends.get(&id).cloned().unwrap_or_default();
    assert!(
        !tags.is_empty() && tags.iter().all(BackendTag::is_gpu),
        "not on the GPU: {tags:?} ({p:?})"
    );
    assert!(out.report.gpu_notices.is_empty());
    let recs = fx.records();
    assert!(!recs.is_empty());
    assert!(recs.iter().all(|j| j.did_gpu_work() && j.result.is_ok()));
    field(out.result.unwrap())
}

fn params() -> Params {
    Params::defaults(basic_noise::SPEC.params)
}

fn set(p: Params, id: &str, v: ParamValue) -> Params {
    p.with(id, v)
}

fn e(s: &str) -> ParamValue {
    ParamValue::Enum(s.into())
}

/// Every setting the kernel covers, labelled.
fn settings() -> Vec<(String, Params)> {
    let mut v = Vec::new();
    for kind in ["fbm", "ridged", "billow"] {
        for basis in ["gradient", "value", "simplex"] {
            for warp in [0.0, 250.0] {
                let p = set(params(), "kind", e(kind));
                let p = set(p, "basis", e(basis));
                let p = set(p, "warp", ParamValue::Float(warp));
                let p = set(p, "period", ParamValue::Float(900.0));
                let p = set(p, "seed", ParamValue::Seed(17));
                v.push((format!("{kind}/{basis}/warp {warp}"), p));
            }
        }
    }
    for cv in ["nearest", "second", "edge"] {
        for (jitter, warp) in [(1.0, 0.0), (0.4, 0.0), (1.0, 400.0)] {
            let p = set(params(), "kind", e("cellular"));
            let p = set(p, "cell_value", e(cv));
            let p = set(p, "jitter", ParamValue::Float(jitter));
            let p = set(p, "warp", ParamValue::Float(warp));
            let p = set(p, "period", ParamValue::Float(300.0));
            v.push((format!("cellular/{cv}/jitter {jitter}/warp {warp}"), p));
        }
    }
    // extremes of the settings: 16 octaves at the shortest period, high lacunarity and
    // roughness, large base and amplitude
    let p = set(params(), "octaves", ParamValue::Int(16));
    let p = set(p, "period", ParamValue::Float(10.0));
    v.push(("fbm/16 octaves/period 10".into(), p));
    let p = set(params(), "lacunarity", ParamValue::Float(4.0));
    let p = set(p, "roughness", ParamValue::Float(1.0));
    let p = set(p, "kind", e("ridged"));
    let p = set(p, "basis", e("simplex"));
    v.push(("ridged/simplex/lacunarity 4/roughness 1".into(), p));
    let p = set(params(), "amplitude", ParamValue::Float(16_384.0));
    let p = set(p, "base", ParamValue::Float(-16_384.0));
    v.push(("fbm/amplitude 16384/base -16384".into(), p));
    v
}

fn compare(label: &str, cpu: &Field, gpu: &Field, span: f32) -> f32 {
    assert_eq!(cpu.region, gpu.region, "{label}");
    assert!(gpu.all_finite(), "{label}: not finite");
    let rep = GpuTol::SMOOTH.compare(cpu.data(), gpu.data(), span);
    assert!(
        rep.pass,
        "{label}: max {:.3e}, rms {:.3e} of the span, {} outliers",
        rep.max_abs / span,
        rep.rms / span,
        rep.outliers
    );
    rep.max_abs / span
}

fn device() -> Option<(
    std::sync::MutexGuard<'static, ()>,
    Arc<terrane_gpu::executor::WgpuExecutor>,
)> {
    let g = runner::serial();
    let d = runner::device()?;
    Some((g, d))
}

// ---- tests ----------------------------------------------------------------------------------

/// Rule 12 through the testkit runner (all ten checks, tier from `TERRANE_TIER`).
#[test]
fn rule_12() {
    let report = check_gpu_kernels(terrane_pack_basic::register, attach_noise, Tier::from_env());
    println!("{}", report.summary());
    if let Some(why) = &report.skipped {
        println!("skipped: {why}");
        return;
    }
    report.assert_ok();
    let k = report
        .kernels
        .iter()
        .find(|k| k.type_id == "basic.noise")
        .expect("basic.noise checked");
    for c in Check::ALL {
        assert!(k.passed(c), "{c:?}:\n{}", k.summary());
    }
}

#[test]
fn every_setting_matches_the_cpu() {
    let Some((_g, exec)) = device() else { return };
    let span = WorldInfo::default().height_span();
    // odd size and offset, 8 m pixels
    let r = Region::on_grid(8.0, -77, 131, 203, 97);
    let mut worst = 0.0f32;
    for (label, p) in settings() {
        assert!(
            NOISE_KERNEL.supports(&p, Quality::Preview, LevelInfo::FINAL, &exec_caps(&exec)),
            "{label}"
        );
        let c = cpu(&p, r);
        let t = Instant::now();
        let g = gpu(&exec, &p, r);
        let d = compare(&label, &c, &g, span);
        println!(
            "{label}: max {d:.2e} of the span, {} bit-equal of {}, {:.0} ms",
            c.data()
                .iter()
                .zip(g.data())
                .filter(|(a, b)| a.to_bits() == b.to_bits())
                .count(),
            c.data().len(),
            t.elapsed().as_secs_f64() * 1e3
        );
        worst = worst.max(d);
    }
    println!("worst difference: {worst:.2e} of the height span");
}

fn exec_caps(exec: &Arc<terrane_gpu::executor::WgpuExecutor>) -> terrane_core::gpu::types::GpuCaps {
    use terrane_core::gpu::types::GpuExecutor;
    exec.caps().clone()
}

#[test]
fn far_corner_of_a_256k_grid() {
    let Some((_g, exec)) = device() else { return };
    let world = WorldInfo::default();
    let span = world.height_span();
    let far = far_corner_region(&world, GRID_256K, 256);
    let [fx, fy] = far.world_px();
    assert_eq!([fx, fy], [262_144 - 256, 262_144 - 256]);
    // the same pattern near the origin, for the banding comparison
    let near = Region::on_grid(far.px, 3, 5, far.w, far.h);
    for (label, p) in settings() {
        // the shortest period (160 pixels of 1/16 m) down to 5 pixels in the last octave, so
        // that every pixel step changes the value
        let p = set(p, "period", ParamValue::Float(10.0));
        let p = set(p, "octaves", ParamValue::Int(6));
        let p = set(p, "warp", ParamValue::Float(0.0));
        let c = cpu(&p, far);
        let g = gpu(&exec, &p, far);
        compare(&format!("far corner {label}"), &c, &g, span);
        let gn = gpu(&exec, &p, near);
        let (eq_far, d2_far) = row_stats(&g);
        let (eq_near, d2_near) = row_stats(&gn);
        let (eq_cpu, _) = row_stats(&c);
        // no flat steps beyond those of the CPU, and the same roughness as near the origin
        assert!(eq_far <= eq_cpu + eq_near, "{label}: {eq_far} flat steps");
        assert!(
            d2_far < 2.0 * d2_near && d2_near < 2.0 * d2_far,
            "{label}: second differences {d2_far} far vs {d2_near} near"
        );
    }
}

/// Equal neighbours along the rows, and the mean absolute second difference.
fn row_stats(f: &Field) -> (usize, f32) {
    let w = f.region.w as usize;
    let d = f.data();
    let mut eq = 0;
    let mut s2 = 0.0f64;
    let mut n = 0u64;
    for row in d.chunks(w) {
        eq += row.windows(2).filter(|p| p[0] == p[1]).count();
        for t in row.windows(3) {
            s2 += f64::from((t[0] - 2.0 * t[1] + t[2]).abs());
            n += 1;
        }
    }
    (eq, (s2 / n.max(1) as f64) as f32)
}

#[test]
fn gpu_tiles_equal_gpu_whole() {
    let Some((_g, exec)) = device() else { return };
    let whole = Region::on_grid(4.0, 1001, -333, 150, 110);
    for (label, p) in settings() {
        let w = gpu(&exec, &p, whole);
        let mut acc = Field::new(w.kind, whole);
        for (x, y, tw, th) in [
            (0, 0, 61, 47),
            (61, 0, 89, 47),
            (0, 47, 77, 63),
            (77, 47, 73, 63),
        ] {
            let t = Region::on_grid(4.0, 1001 + x, -333 + y, tw, th);
            acc.paste(&gpu(&exec, &p, t)).unwrap();
        }
        assert!(w.bits_eq(&acc), "{label}: GPU tiles differ from GPU whole");
    }
}

#[test]
fn a_4096_request_in_2048_tiles_has_no_seam() {
    let Some((_g, exec)) = device() else { return };
    let world = WorldInfo::default();
    let span = world.height_span();
    let p = set(params(), "kind", e("ridged"));
    let p = set(p, "warp", ParamValue::Float(500.0));
    let p = set(p, "period", ParamValue::Float(2000.0));
    let r = world.grid_region(4096);
    let (g, id) = graph(&p);
    let (fx, o) = gpu_setup(&exec);
    let topts = TiledOpts {
        tile_px: 2048,
        force: true,
        ..TiledOpts::default()
    };
    let t = Instant::now();
    let out = tiled::evaluate(
        &engine(),
        &g,
        &PortRef::new(id, "height"),
        r,
        &o,
        &topts,
        &CancelToken::new(),
    );
    let ms = t.elapsed().as_secs_f64() * 1e3;
    assert!(!out.stats.direct, "ran in direct mode");
    assert_eq!(out.stats.tiles, 4);
    assert!(out.report.gpu_notices.is_empty());
    let jobs = fx.records();
    assert!(jobs.len() >= 4, "{} GPU jobs", jobs.len());
    assert!(jobs.iter().all(|j| j.did_gpu_work() && j.result.is_ok()));
    let f = field(out.result.unwrap());
    assert_eq!(f.region, r);
    assert!(f.all_finite());
    println!(
        "4096 px in 2048 tiles: {ms:.0} ms, {} GPU jobs ({:.1} ns/px, lavapipe, estimate)",
        jobs.len(),
        ms * 1e6 / (4096.0 * 4096.0)
    );
    // Strips across both seams: the tiled result equals a direct GPU run on the strip bit for
    // bit, and the CPU within tolerance; the step across the seam is like any other step.
    let [gx, gy] = r.world_px();
    let strips = [
        Region::on_grid(r.px, gx + 2048 - 16, gy, 32, 4096),
        Region::on_grid(r.px, gx, gy + 2048 - 16, 4096, 32),
    ];
    for s in strips {
        let tiled = f.crop(&s).unwrap();
        let direct = gpu(&exec, &p, s);
        assert!(
            tiled.bits_eq(&direct),
            "seam strip {s:?} differs from a direct GPU run"
        );
        compare("seam strip", &cpu(&p, s), &tiled, span);
    }
    // the largest step across the seam is not above the largest step next to it
    let step = |x: u32| -> f32 {
        (0..4096)
            .map(|y| (f.get(x + 1, y, 0).unwrap() - f.get(x, y, 0).unwrap()).abs())
            .fold(0.0, f32::max)
    };
    let seam = step(2047);
    let next = step(2045).max(step(2046)).max(step(2048)).max(step(2049));
    assert!(seam <= 1.5 * next, "seam step {seam} vs {next}");
}

/// The Noise node with another `impl_version`: the kernel is stale and not attached.
struct NewerNoise(&'static NodeSpec);

impl Node for NewerNoise {
    fn spec(&self) -> &'static NodeSpec {
        self.0
    }
    fn conformance(&self) -> ConformanceCfg {
        basic_noise::Noise.conformance()
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        basic_noise::Noise.eval(ctx)
    }
}

#[test]
fn stale_kernel_is_refused() {
    // the kernel matches the node of pack basic
    let reg = registry();
    let mut k = GpuRegistry::for_nodes(&reg);
    attach_noise(&mut k);
    assert!(k.problems().is_empty());
    assert!(k.lookup("basic.noise").is_some());
    assert!(!k.is_stale("basic.noise"));
    assert_eq!(NOISE_KSPEC.for_impl_version, basic_noise::SPEC.impl_version);
    // a node with a raised impl_version makes it stale
    let spec: &'static NodeSpec = Box::leak(Box::new(NodeSpec {
        impl_version: basic_noise::SPEC.impl_version + 1,
        ..basic_noise::SPEC
    }));
    let mut reg = Registry::new();
    reg.try_add(Arc::new(NewerNoise(spec))).unwrap();
    let mut k = GpuRegistry::for_nodes(&reg);
    assert!(matches!(
        k.try_attach(&NOISE_KERNEL),
        Err(AttachError::Stale(_))
    ));
    let mut k = GpuRegistry::for_nodes(&reg);
    attach_noise(&mut k);
    assert!(k.lookup("basic.noise").is_none());
    assert_eq!(k.problems().len(), 1);
    // the whole crate's attach() covers the node too
    let mut k = GpuRegistry::for_nodes(&registry());
    terrane_gpu_kernels::attach(&mut k);
    assert!(k.lookup("basic.noise").is_some());
    assert!(!k.is_stale("basic.noise"));
}

/// Speed table of the kernel on this device (estimates: lavapipe on a shared machine).
#[test]
#[ignore = "speed table, run by hand"]
fn speed_table() {
    let Some((_g, exec)) = device() else { return };
    let r = Region::on_grid(16.0, 0, 0, 1024, 1024);
    let rows: Vec<(String, Params)> = vec![
        ("defaults (gradient, 8 octaves)".into(), params()),
        ("value".into(), set(params(), "basis", e("value"))),
        ("simplex".into(), set(params(), "basis", e("simplex"))),
        (
            "16 octaves".into(),
            set(params(), "octaves", ParamValue::Int(16)),
        ),
        ("cellular".into(), set(params(), "kind", e("cellular"))),
        (
            "fBm + warp".into(),
            set(params(), "warp", ParamValue::Float(1000.0)),
        ),
    ];
    for (label, p) in rows {
        gpu(&exec, &p, r); // pipeline compile
        let t = Instant::now();
        gpu(&exec, &p, r);
        let gpu_ns = t.elapsed().as_secs_f64() * 1e9 / f64::from(r.w * r.h);
        let t = Instant::now();
        cpu(&p, r);
        let cpu_ns = t.elapsed().as_secs_f64() * 1e9 / f64::from(r.w * r.h);
        println!("| {label} | {gpu_ns:.0} | {cpu_ns:.0} |");
    }
}

/// The noise kernel without its `supports` limit (for the calibration).
struct AlwaysNoise;

impl GpuKernel for AlwaysNoise {
    fn spec(&self) -> &'static terrane_core::gpu::types::GpuKernelSpec {
        &NOISE_KSPEC
    }
    fn eval(
        &self,
        ctx: &mut EvalCtx,
        gx: &mut dyn terrane_core::gpu::types::GpuCtx,
    ) -> Result<(), terrane_core::gpu::types::GpuError> {
        NOISE_KERNEL.eval(ctx, gx)
    }
}

/// The measured warp error against the estimate `noise::warp_error` (run by hand; the ratio
/// must stay well below 1 for the limit of `supports` to hold).
#[test]
#[ignore = "calibration table, run by hand"]
fn warp_error_calibration() {
    use terrane_gpu_kernels::noise::{Settings, warp_error};
    let Some((_g, exec)) = device() else { return };
    let r = Region::on_grid(2.0, 5000, -7000, 384, 384);
    let mut worst = 0.0f32;
    for kind in ["fbm", "ridged", "billow", "cellular"] {
        for basis in ["gradient", "simplex", "value"] {
            if kind == "cellular" && basis != "gradient" {
                continue;
            }
            for (period, warp, oct, rough) in [
                (900.0, 600.0, 8, 0.5),
                (200.0, 3000.0, 8, 0.5),
                (50.0, 2000.0, 12, 0.7),
                (4000.0, 20_000.0, 8, 0.5),
                (30.0, 400.0, 16, 1.0),
            ] {
                let p = set(params(), "kind", e(kind));
                let p = set(p, "basis", e(basis));
                let p = set(p, "period", ParamValue::Float(period));
                let p = set(p, "warp", ParamValue::Float(warp));
                let p = set(p, "octaves", ParamValue::Int(oct));
                let p = set(p, "roughness", ParamValue::Float(rough));
                let s = Settings::from_params(&p, 0).unwrap();
                let est = warp_error(&s, &s.fbm.plan().unwrap());
                let c = cpu(&p, r);
                let g = gpu_with(&exec, &AlwaysNoise, &p, r);
                let rep = GpuTol::SMOOTH.compare(c.data(), g.data(), 1.0);
                let got = rep.max_abs / s.amplitude;
                let ratio = got / est;
                worst = worst.max(ratio);
                println!(
                    "{kind}/{basis} period {period} warp {warp} octaves {oct} roughness {rough}: \
                     measured {got:.2e}, estimate {est:.2e}, ratio {ratio:.3}"
                );
            }
        }
    }
    println!("worst ratio {worst:.3}");
    assert!(
        worst < 1.0 / 3.0,
        "the estimate is not conservative enough: {worst}"
    );
}

// ---- octave fade (HR7) ----------------------------------------------------------------------

/// The Noise node with the octave fade on by default, so that the rule-12 harness draws its
/// parameter sets around a faded sum.
struct FadedNoise(&'static NodeSpec);

impl Node for FadedNoise {
    fn spec(&self) -> &'static NodeSpec {
        self.0
    }
    fn conformance(&self) -> ConformanceCfg {
        basic_noise::Noise.conformance()
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        basic_noise::Noise.eval(ctx)
    }
}

fn faded_noise() -> Arc<FadedNoise> {
    use terrane_core::params::{ParamKind, ParamSpec};
    let params: Vec<ParamSpec> = basic_noise::SPEC
        .params
        .iter()
        .map(|p| {
            let mut p = *p;
            if let (ParamKind::Bool { default }, "octave_fade") = (&mut p.kind, p.id) {
                *default = true;
            }
            p
        })
        .collect();
    let params: &'static [ParamSpec] = Box::leak(params.into_boxed_slice());
    Arc::new(FadedNoise(Box::leak(Box::new(NodeSpec {
        params,
        ..basic_noise::SPEC
    }))))
}

/// Rule 12 with the octave fade on, at three pixel sizes (request sizes on the default world:
/// quick 128, 256 and 512 px; full 256, 512 and 1024 px).
#[test]
fn rule_12_with_the_octave_fade_at_three_pixel_sizes() {
    use terrane_testkit_gpu::parity::GpuChecker;
    if runner::device().is_none() {
        println!("skipped: no GPU device");
        return;
    }
    let tier = Tier::from_env();
    let sizes = match tier {
        Tier::Quick => [128, 256, 512],
        Tier::Full => [256, 512, 1024],
    };
    for size in sizes {
        let report = GpuChecker::new(faded_noise(), &NOISE_KERNEL)
            .tier(tier)
            .size(size)
            .run();
        println!("{size} px:\n{}", report.summary());
        for c in Check::ALL {
            assert!(report.passed(c), "{size} px, {c:?}:\n{}", report.summary());
        }
    }
}

/// Every summed setting with the fade on at three pixel sizes (8, 32 and 128 m: no octave,
/// some octaves and most octaves faded), strict GPU against the CPU.
#[test]
fn every_setting_with_the_octave_fade_matches_the_cpu() {
    let Some((_g, exec)) = device() else { return };
    let span = WorldInfo::default().height_span();
    for px in [8.0, 32.0, 128.0] {
        let r = Region::on_grid(px, -77, 131, 203, 97);
        for (label, p) in settings() {
            if label.starts_with("cellular") {
                continue;
            }
            let p = set(p, "octave_fade", ParamValue::Bool(true));
            let c = cpu(&p, r);
            let g = gpu(&exec, &p, r);
            let d = compare(&format!("{label} fade at {px} m"), &c, &g, span);
            println!("{label}, fade at {px} m: max {d:.2e} of the span");
        }
    }
}

#[test]
fn the_new_kernel_version_is_tested_again() {
    use terrane_core::gpu::cost::CostTable;
    // self-test results and costs are stored per kernel version: the fade (HR7) raised it, so
    // results stored for the old kernel are not used for the new one
    assert_eq!(NOISE_KSPEC.kernel_version, 2);
    assert_ne!(
        CostTable::key("basic.noise", NOISE_KSPEC.kernel_version),
        CostTable::key("basic.noise", 1)
    );
}

// ---- rule 12 over the ported kinds only (M2.5 verify) ------------------------------------------

/// The Noise node with the kind and cell value options that the kernel declines (HR12: CPU only)
/// removed, so that every random parameter set of rule 12 runs on the GPU. With the full option
/// lists, sets 1 and 3 draw Exponential and the harness leaves them out.
fn ported_noise() -> Arc<FadedNoise> {
    use terrane_core::params::{ParamKind, ParamSpec};
    use terrane_gpu_kernels::noise::{CPU_ONLY_CELL_VALUES, CPU_ONLY_KINDS};
    let params: Vec<ParamSpec> = basic_noise::SPEC
        .params
        .iter()
        .map(|p| {
            let mut p = *p;
            let cpu_only: &[&str] = match p.id {
                "kind" => CPU_ONLY_KINDS,
                "cell_value" => CPU_ONLY_CELL_VALUES,
                _ => &[],
            };
            if let ParamKind::Enum { options, .. } = &mut p.kind {
                let kept: Vec<(&'static str, &'static str)> = options
                    .iter()
                    .filter(|(id, _)| !cpu_only.contains(id))
                    .copied()
                    .collect();
                *options = Box::leak(kept.into_boxed_slice());
            }
            p
        })
        .collect();
    let params: &'static [ParamSpec] = Box::leak(params.into_boxed_slice());
    Arc::new(FadedNoise(Box::leak(Box::new(NodeSpec {
        params,
        ..basic_noise::SPEC
    }))))
}

#[test]
fn rule_12_with_the_ported_kinds_runs_every_set_on_the_gpu() {
    use terrane_testkit_gpu::parity::GpuChecker;
    if runner::device().is_none() {
        println!("skipped: no GPU device");
        return;
    }
    let report = GpuChecker::new(ported_noise(), &NOISE_KERNEL)
        .tier(Tier::from_env())
        .run();
    let summary = report.summary();
    println!("{summary}");
    for c in Check::ALL {
        assert!(report.passed(c), "{c:?}:\n{summary}");
    }
    // A set may still be declined for another documented reason (a strong warp on fine
    // detail), but never for its kind or cell value, and set 1 (Exponential with the full
    // option lists) now runs on the GPU.
    let node = ported_noise();
    for set in 0..Tier::from_env().param_sets(&node.conformance()) {
        let p = terrane_testkit::cfg::random_params(
            node.spec().params,
            set,
            terrane_testkit::cfg::PARAM_SEED,
        );
        assert!(!terrane_gpu_kernels::noise::is_cpu_only(&p), "set {set}");
    }
    assert!(summary.contains("set 1:"), "set 1 left out:\n{summary}");
}
