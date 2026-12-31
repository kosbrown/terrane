//! GP4a: the GPU kernel of `basic.blur` against the CPU reference (`ops::blur` of E2, through
//! pack basic), on the shared test device (lavapipe here). Run (one process, one device):
//!
//! `tools/agent-env.sh GP4a gpu -- cargo test -p terrane-gpu-kernels --test blur_parity -- --test-threads=1`
//!
//! - `rule_12`: every check of rule 12 (terrane-testkit-gpu) for the kernel, tier from
//!   `TERRANE_TIER`;
//! - `impulse_response_on_the_gpu`: E2's impulse-response test (`ops::blur`), on the GPU path;
//! - `render_matches_the_cpu`: radii from 0 to 64 px, sources that cover the halo and sources
//!   that do not (edge pixels repeat), colour input (channel 0), against `ops::blur::gaussian`;
//! - `every_radius_through_the_engine`: noise (CPU) into blur (strict GPU) against the CPU;
//! - `gpu_tiles_equal_gpu_whole`: GPU tiles pasted together against one GPU request;
//! - `a_4096_tiled_build_of_noise_and_blur`: forced GPU (both kernels), 2048 px tiles, written
//!   to two tile stores with manifests, against the CPU;
//! - `stale_kernel_is_refused`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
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
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::gpu::cost::StaticCost;
use terrane_core::gpu::registry::{AttachError, GpuRegistry};
use terrane_core::gpu::types::{ComputePolicy, GpuExecutor, GpuKernel, GpuSetup, GpuTol, SelfTest};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::ops::blur::{gauss_taps, gaussian, halo_px};
use terrane_core::ops::hash::hash_unit;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_core::tile::codec::Codec;
use terrane_core::tile::store::{LayerSpec, StoreManifest, StoreOptions, TileStore};
use terrane_core::world::WorldInfo;
use terrane_gpu::executor::WgpuExecutor;
use terrane_gpu_kernels::blur::{BLUR_KERNEL, BLUR_KSPEC, render};
use terrane_gpu_kernels::noise::NOISE_KERNEL;
use terrane_pack_basic::blur as basic_blur;
use terrane_testkit::cfg::Tier;
use terrane_testkit_gpu::faulty::FaultyExecutor;
use terrane_testkit_gpu::parity::{Check, check_gpu_kernels};
use terrane_testkit_gpu::runner;

// ---- harness --------------------------------------------------------------------------------

fn attach_blur(k: &mut GpuRegistry) {
    k.attach(&BLUR_KERNEL);
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    Arc::new(r)
}

fn engine() -> ParallelExecutor {
    ParallelExecutor::new(Arc::new(Engine::new(registry(), Budget::new(4 << 30))))
}

/// Noise (period 900 m, 6 octaves, amplitude 800 m) into Blur with `radius`.
fn graph(radius: f64) -> (GraphSnapshot, NodeId, NodeId) {
    let mut g = GraphDoc::new();
    let mut n = NodeDoc::new("basic.noise");
    n.params = Params::defaults(terrane_pack_basic::noise::SPEC.params)
        .with("period", ParamValue::Float(900.0))
        .with("octaves", ParamValue::Int(6))
        .with("amplitude", ParamValue::Float(800.0))
        .with("seed", ParamValue::Seed(5));
    let nid = g.add_node(n);
    let mut b = NodeDoc::new("basic.blur");
    b.params = Params::defaults(basic_blur::SPEC.params).with("radius", ParamValue::Float(radius));
    let bid = g.add_node(b);
    g.connect(Edge {
        from: PortRef::new(nid, "height"),
        to: PortRef::new(bid, "height"),
        slot: 0,
    })
    .unwrap();
    (GraphSnapshot::new(g, 0), nid, bid)
}

fn base_opts() -> EvalOpts {
    EvalOpts {
        world: WorldInfo::default(),
        threads: runner::eval_threads(),
        ..EvalOpts::build(DEFAULT_CONTEXT_RES)
    }
}

/// A strict, GPU-preferred setup with `kernels` on a fresh wrapper of the shared device.
fn gpu_setup(
    exec: &Arc<WgpuExecutor>,
    kernels: &[&'static dyn GpuKernel],
) -> (Arc<FaultyExecutor>, EvalOpts) {
    let mut k = GpuRegistry::for_nodes(&registry());
    for &kernel in kernels {
        k.attach(kernel);
    }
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

fn cpu(radius: f64, r: Region) -> Arc<Field> {
    let (g, _, id) = graph(radius);
    let out = engine().evaluate(
        &g,
        &PortRef::new(id, "height"),
        r,
        &base_opts(),
        &CancelToken::new(),
    );
    field(out.result.unwrap())
}

/// A strict GPU run of the blur (the noise on the CPU) that must have run on the GPU.
fn gpu(exec: &Arc<WgpuExecutor>, radius: f64, r: Region) -> Arc<Field> {
    let (g, _, id) = graph(radius);
    let (fx, o) = gpu_setup(exec, &[&BLUR_KERNEL]);
    let out = engine().evaluate(&g, &PortRef::new(id, "height"), r, &o, &CancelToken::new());
    let tags = out.exec.backends.get(&id).cloned().unwrap_or_default();
    assert!(
        !tags.is_empty() && tags.iter().all(BackendTag::is_gpu),
        "not on the GPU: {tags:?} (radius {radius})"
    );
    assert!(out.report.gpu_notices.is_empty());
    let recs = fx.records();
    assert!(!recs.is_empty());
    assert!(recs.iter().all(|j| j.did_gpu_work() && j.result.is_ok()));
    field(out.result.unwrap())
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

fn bit_equal(a: &Field, b: &Field) -> usize {
    a.data()
        .iter()
        .zip(b.data())
        .filter(|(x, y)| x.to_bits() == y.to_bits())
        .count()
}

/// `render` in one GPU job on the device.
fn run_render(exec: &Arc<WgpuExecutor>, src: &Field, out: Region, sigma_m: f64) -> Field {
    let mut res = None;
    let mut job = |gx: &mut dyn terrane_core::gpu::types::GpuCtx| {
        res = Some(render(gx, src, out, sigma_m)?);
        Ok(())
    };
    exec.run(64 << 20, &mut job).unwrap();
    res.unwrap()
}

/// Hash noise in -500..500 on `r` with `ch` channels.
fn hash_field(r: Region, ch: u8) -> Field {
    let [ix, iy] = r.world_px();
    let mut f = Field::with_channels(
        if ch == 1 {
            FieldKind::Height
        } else {
            FieldKind::Color
        },
        r,
        ch,
    );
    for y in 0..r.h {
        for x in 0..r.w {
            for c in 0..ch {
                let v = hash_unit(11, u32::from(c), ix + i64::from(x), iy + i64::from(y), 0);
                f.set(x, y, c, 1000.0 * v - 500.0);
            }
        }
    }
    f.with_unit(Unit::Metres)
}

/// Channel 0 of a field (the node's input rule).
fn ch0(f: &Field) -> Field {
    let mut o = Field::new(FieldKind::Scalar, f.region).with_unit(f.unit);
    let c = f.channels as usize;
    for (d, s) in o.data_mut().iter_mut().zip(f.data().chunks_exact(c)) {
        *d = s[0];
    }
    o
}

// ---- tests ----------------------------------------------------------------------------------

/// Rule 12 through the testkit runner (all ten checks, tier from `TERRANE_TIER`).
#[test]
fn rule_12() {
    let report = check_gpu_kernels(terrane_pack_basic::register, attach_blur, Tier::from_env());
    println!("{}", report.summary());
    if let Some(why) = &report.skipped {
        println!("skipped: {why}");
        return;
    }
    report.assert_ok();
    let k = report
        .kernels
        .iter()
        .find(|k| k.type_id == "basic.blur")
        .expect("basic.blur checked");
    for c in Check::ALL {
        assert!(k.passed(c), "{c:?}:\n{}", k.summary());
    }
}

/// E2's `impulse_response_is_the_kernel` (terrane-core `ops::blur`), with the GPU path.
#[test]
fn impulse_response_on_the_gpu() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let r = Region::on_grid(2.0, -20, 5, 41, 41);
    let mut f = Field::new(FieldKind::Height, r);
    f.set(20, 20, 0, 1.0);
    let sigma_m = 6.0; // 3 px
    let out = run_render(&exec, &f, r, sigma_m);
    let t = gauss_taps(3.0);
    let mut sum = 0.0f64;
    for y in 0..41u32 {
        for x in 0..41u32 {
            let dx = (i64::from(x) - 20).unsigned_abs() as usize;
            let dy = (i64::from(y) - 20).unsigned_abs() as usize;
            let want = if dx <= 9 && dy <= 9 {
                t.weights[dx] * t.weights[dy]
            } else {
                0.0
            };
            let got = out.get(x, y, 0).unwrap();
            assert!((got - want).abs() < 1e-7, "({x},{y}) {got} vs {want}");
            sum += f64::from(got);
        }
    }
    assert!((sum - 1.0).abs() < 1e-5);
    let c = f64::from(t.weights[0]);
    assert!((c - 1.0 / ((2.0 * std::f64::consts::PI).sqrt() * 3.0)).abs() < 1e-3);
    // and the CPU gives the same response within float rounding
    let cpu = gaussian(&f, r, sigma_m).unwrap();
    for (a, b) in cpu.data().iter().zip(out.data()) {
        assert!((a - b).abs() < 1e-8);
    }
}

#[test]
fn render_matches_the_cpu() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let span = WorldInfo::default().height_span();
    let out = Region::on_grid(4.0, -37, 91, 133, 71);
    let mut worst = 0.0f32;
    for sigma_px in [0.0, 0.3, 1.0, 2.5, 7.0, 16.0, 33.3, 64.0] {
        let sigma_m = sigma_px * 4.0;
        let h = halo_px(sigma_m, 4.0);
        // the source covers the halo (tiles equal whole) / is the output only (edges repeat) /
        // is offset and smaller than the halo on one side
        let srcs = [
            out.expand_px(h),
            out,
            Region::on_grid(4.0, -40, 80, 150, 70),
        ];
        for (k, sr) in srcs.into_iter().enumerate() {
            let src = hash_field(sr, 1);
            let c = gaussian(&src, out, sigma_m).unwrap();
            let g = run_render(&exec, &src, out, sigma_m);
            assert_eq!(g.kind, c.kind);
            assert_eq!(g.unit, c.unit);
            let d = compare(&format!("sigma {sigma_px} px, source {k}"), &c, &g, span);
            println!(
                "sigma {sigma_px} px, source {k}: max {d:.2e} of the span, {} of {} bit-equal",
                bit_equal(&c, &g),
                c.data().len()
            );
            worst = worst.max(d);
        }
    }
    // colour input: channel 0 is blurred
    let src = hash_field(out.expand_px(6), 4);
    let c = gaussian(&ch0(&src), out, 8.0).unwrap();
    let g = run_render(&exec, &src, out, 8.0);
    assert_eq!(g.channels, 1);
    assert_eq!(g.kind, FieldKind::Scalar);
    worst = worst.max(compare("colour input", &c, &g, span));
    println!("worst difference: {worst:.2e} of the height span");
}

/// Radii the node is used with, through the engine: noise on the CPU, blur on the GPU.
#[test]
fn every_radius_through_the_engine() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let span = WorldInfo::default().height_span();
    let r = Region::on_grid(8.0, -77, 131, 203, 97);
    for radius in [0.0, 5.0, 10.0, 100.0, 333.0, 1000.0] {
        let c = cpu(radius, r);
        let t = Instant::now();
        let g = gpu(&exec, radius, r);
        let d = compare(&format!("radius {radius} m"), &c, &g, span);
        println!(
            "radius {radius} m: max {d:.2e} of the span, {} of {} bit-equal, {:.0} ms",
            bit_equal(&c, &g),
            c.data().len(),
            t.elapsed().as_secs_f64() * 1e3
        );
    }
}

#[test]
fn gpu_tiles_equal_gpu_whole() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let whole = Region::on_grid(4.0, 1001, -333, 150, 110);
    for radius in [3.0, 40.0, 150.0] {
        let w = gpu(&exec, radius, whole);
        let mut acc = Field::new(w.kind, whole);
        for (x, y, tw, th) in [
            (0, 0, 61, 47),
            (61, 0, 89, 47),
            (0, 47, 77, 63),
            (77, 47, 73, 63),
        ] {
            let t = Region::on_grid(4.0, 1001 + x, -333 + y, tw, th);
            acc.paste(&gpu(&exec, radius, t)).unwrap();
        }
        assert!(
            w.bits_eq(&acc.with_unit(w.unit)),
            "radius {radius}: GPU tiles differ from GPU whole"
        );
    }
}

/// B4: the pool of a software or integrated adapter is RAM and counts in the budget of the
/// engine. A full pool and little free memory make no step fail and change no bit.
#[test]
fn gpu_memory_in_a_tight_ram_budget_changes_nothing() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let r = Region::on_grid(4.0, 0, 0, 1024, 1024);
    let (cpu_free, gpu_free) = (cpu(40.0, r), gpu(&exec, 40.0, r));
    let e = engine();
    let ram = e.engine().budget().clone();
    exec.pool().empty_idle();
    exec.set_ram_budget(ram.clone());
    exec.run(0, &mut |gx| gx.alloc(16 << 20, 1, 1).map(|_| ()))
        .unwrap();
    assert!(ram.used() >= 64 << 20, "the pool counts: {}", ram.used());
    // the free memory falls below what the pool holds; no GPU job runs
    ram.set_cap(32 << 20);
    // a CPU step that asks the engine for its memory (without inputs: one empty mask)
    let mut doc = GraphDoc::new();
    let mask = doc.add_node(NodeDoc::new("basic.combine_masks"));
    let out = e.evaluate(
        &GraphSnapshot::new(doc, 0),
        &PortRef::new(mask, "mask"),
        Region::on_grid(4.0, 0, 0, 2048, 2048),
        &base_opts(),
        &CancelToken::new(),
    );
    let cpu_step = out.result.map(|d| field(d).data().len());
    let (g, _, id) = graph(40.0);
    let run = |o: &EvalOpts| {
        let out = e.evaluate(&g, &PortRef::new(id, "height"), r, o, &CancelToken::new());
        field(out.result.unwrap())
    };
    let tight_cpu = run(&base_opts());
    let (_fx, o) = gpu_setup(&exec, &[&BLUR_KERNEL]);
    let tight_gpu = run(&o);
    let idle = exec.pool().stats().idle_bytes;
    exec.pool().set_ram_budget(None);
    exec.pool().empty_idle();
    assert_eq!(
        cpu_step.ok(),
        Some(2048 * 2048),
        "a CPU step beside a full pool"
    );
    assert!(cpu_free.bits_eq(&tight_cpu));
    assert!(gpu_free.bits_eq(&tight_gpu));
    assert_eq!(idle, 0, "the GPU job gave its memory back");
}

/// The idle buffers of a pool that is RAM are not a reason to refuse memory to a step: they go
/// when the step needs their place, also at the limit that the user set.
#[test]
fn a_step_that_needs_the_place_of_idle_gpu_buffers_gets_it() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let e = ParallelExecutor::new(Arc::new(Engine::new(registry(), Budget::new(96 << 20))));
    let ram = e.engine().budget().clone();
    exec.pool().empty_idle();
    exec.set_ram_budget(ram.clone());
    exec.run(0, &mut |gx| gx.alloc(16 << 20, 1, 1).map(|_| ()))
        .unwrap();
    let pool = ram.used();
    // an empty mask of 64 MiB
    let mut doc = GraphDoc::new();
    let mask = doc.add_node(NodeDoc::new("basic.combine_masks"));
    let out = e.evaluate(
        &GraphSnapshot::new(doc, 0),
        &PortRef::new(mask, "mask"),
        Region::on_grid(4.0, 0, 0, 4096, 4096),
        &base_opts(),
        &CancelToken::new(),
    );
    exec.pool().set_ram_budget(None);
    exec.pool().empty_idle();
    assert!(pool >= 64 << 20, "the pool counts: {pool}");
    let made = out.result.map(|d| field(d).data().len());
    assert_eq!(made.ok(), Some(4096 * 4096));
}

/// A scratch directory for a tile store, removed by the guard.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("terrane-gp4a-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Self(d)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes `f` into a new tile store at `dir` (tiles of `tile_px`, lossless f32), marks it
/// complete and opens it again.
fn store(dir: &TempDir, f: &Field, tile_px: u32) -> TileStore {
    let layer = LayerSpec::new("height", FieldKind::Height, Codec::F32Zstd).with_unit(Unit::Metres);
    let m = StoreManifest::new(f.region, tile_px, vec![layer]);
    let s = TileStore::create(&dir.0, m, StoreOptions::default()).unwrap();
    let m = s.manifest().clone();
    for ty in 0..m.tiles_y(0) {
        for tx in 0..m.tiles_x(0) {
            let k = s.key("height", 0, tx, ty).unwrap();
            let tr = s.tile_region(k).unwrap();
            s.write_tile(k, f.crop(&tr).unwrap()).unwrap();
        }
    }
    s.wait_writes();
    s.set_complete(true).unwrap();
    drop(s);
    TileStore::open(&dir.0, StoreOptions::default()).unwrap()
}

/// Plan 2.10 / GP4a: a 4096 px request of noise into blur in 2048 px tiles with the GPU forced
/// (both kernels, strict) against the CPU, each written to a tile store whose manifest must be
/// complete. (The build driver of M3 does not exist yet; this is the build's tiled evaluation
/// and its store.)
#[test]
fn a_4096_tiled_build_of_noise_and_blur() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let world = WorldInfo::default();
    let span = world.height_span();
    let r = world.grid_region(4096);
    let radius = 4.0 * r.px; // 4 px
    let (g, nid, bid) = graph(radius);
    let target = PortRef::new(bid, "height");
    let topts = TiledOpts {
        tile_px: 2048,
        force: true,
        ..TiledOpts::default()
    };
    let (fx, o) = gpu_setup(&exec, &[&NOISE_KERNEL, &BLUR_KERNEL]);
    let t = Instant::now();
    let out = tiled::evaluate(&engine(), &g, &target, r, &o, &topts, &CancelToken::new());
    let gpu_ms = t.elapsed().as_secs_f64() * 1e3;
    assert!(!out.stats.direct, "ran in direct mode");
    assert_eq!(out.stats.tiles, 4);
    assert!(out.report.gpu_notices.is_empty());
    let jobs = fx.records();
    assert!(jobs.len() >= 8, "{} GPU jobs", jobs.len());
    assert!(jobs.iter().all(|j| j.did_gpu_work() && j.result.is_ok()));
    let gf = field(out.result.unwrap());
    let t = Instant::now();
    let out = tiled::evaluate(
        &engine(),
        &g,
        &target,
        r,
        &base_opts(),
        &topts,
        &CancelToken::new(),
    );
    let cpu_ms = t.elapsed().as_secs_f64() * 1e3;
    assert!(!out.stats.direct);
    let cf = field(out.result.unwrap());
    println!(
        "4096 px noise + blur in 2048 tiles: GPU {gpu_ms:.0} ms ({} jobs), CPU {cpu_ms:.0} ms \
         (lavapipe, estimates); noise {nid:?}",
        jobs.len()
    );
    assert_eq!(gf.region, r);
    let d = compare("4096 tiled build", &cf, &gf, span);
    println!("max difference {d:.2e} of the span");
    // both stores: complete manifests, every tile present, read back as written
    let (dc, dg) = (TempDir::new("cpu"), TempDir::new("gpu"));
    let sc = store(&dc, &cf, 1024);
    let sg = store(&dg, &gf, 1024);
    for (s, f) in [(&sc, &cf), (&sg, &gf)] {
        assert!(s.is_complete());
        s.manifest().validate().unwrap();
        let m = s.manifest();
        assert!(m.complete);
        assert_eq!(m.region(0), r);
        let want = (m.tiles_x(0) * m.tiles_y(0)) as usize;
        assert_eq!(want, 16);
        assert_eq!(s.tiles_done("height", 0).unwrap().len(), want);
        let back = s
            .read_region("height", r, terrane_core::ops::resample::Filter::Nearest)
            .unwrap();
        assert!(back.data() == f.data());
    }
}

/// The Blur node with another `impl_version`: the kernel is stale and not attached.
struct NewerBlur(&'static NodeSpec);

impl Node for NewerBlur {
    fn spec(&self) -> &'static NodeSpec {
        self.0
    }
    fn conformance(&self) -> ConformanceCfg {
        basic_blur::Blur.conformance()
    }
    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        basic_blur::Blur.halo_m(p, px, input)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        basic_blur::Blur.eval(ctx)
    }
}

#[test]
fn stale_kernel_is_refused() {
    let reg = registry();
    let mut k = GpuRegistry::for_nodes(&reg);
    attach_blur(&mut k);
    assert!(k.problems().is_empty());
    assert!(k.lookup("basic.blur").is_some());
    assert!(!k.is_stale("basic.blur"));
    assert_eq!(BLUR_KSPEC.for_impl_version, basic_blur::SPEC.impl_version);
    let spec: &'static NodeSpec = Box::leak(Box::new(NodeSpec {
        impl_version: basic_blur::SPEC.impl_version + 1,
        ..basic_blur::SPEC
    }));
    let mut reg = Registry::new();
    reg.try_add(Arc::new(NewerBlur(spec))).unwrap();
    let mut k = GpuRegistry::for_nodes(&reg);
    assert!(matches!(
        k.try_attach(&BLUR_KERNEL),
        Err(AttachError::Stale(_))
    ));
    // the whole crate's attach() covers the node
    let mut k = GpuRegistry::for_nodes(&registry());
    terrane_gpu_kernels::attach(&mut k);
    assert!(k.lookup("basic.blur").is_some());
    assert!(!k.is_stale("basic.blur"));
    assert!(BLUR_KERNEL.supports(
        &Params::defaults(basic_blur::SPEC.params),
        Quality::Preview,
        LevelInfo::FINAL,
        exec_caps()
    ));
}

fn exec_caps() -> &'static terrane_core::gpu::types::GpuCaps {
    static C: std::sync::OnceLock<terrane_core::gpu::types::GpuCaps> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        terrane_core::gpu::types::GpuCaps::portable(
            "test",
            terrane_core::gpu::types::AdapterKind::Software,
        )
    })
}

/// Speed table of the kernel on this device (estimates: lavapipe on a shared machine).
#[test]
#[ignore = "speed table, run by hand"]
fn speed_table() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let px = 4.0;
    let out = Region::on_grid(px, 0, 0, 1024, 1024);
    for sigma_px in [4.0, 16.0, 64.0] {
        let sigma_m = sigma_px * px;
        let src = hash_field(out.expand_px(halo_px(sigma_m, px)), 1);
        run_render(&exec, &src, out, sigma_m); // pipeline compile
        let t = Instant::now();
        run_render(&exec, &src, out, sigma_m);
        let gpu_ns = t.elapsed().as_secs_f64() * 1e9 / f64::from(out.w * out.h);
        let t = Instant::now();
        gaussian(&src, out, sigma_m).unwrap();
        let cpu_ns = t.elapsed().as_secs_f64() * 1e9 / f64::from(out.w * out.h);
        println!("| {sigma_px} px | {gpu_ns:.0} | {cpu_ns:.0} |");
    }
}
