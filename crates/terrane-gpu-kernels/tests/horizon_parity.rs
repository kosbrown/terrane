//! GP5: the GPU kernel of `datamaps.occlusion` (horizon scan) against the CPU reference
//! (`terrane_light::horizon`, through pack datamaps), on the shared test device (lavapipe here).
//! Run (one process, one device):
//!
//! `tools/agent-env.sh GP5 gpu -- cargo test -p terrane-gpu-kernels --test horizon_parity -- --test-threads=1`
//!
//! - `rule_12`: every check of rule 12 (terrane-testkit-gpu) for the kernel, tier from
//!   `TERRANE_TIER` (strict mode; within 2/255 of the CPU at the same context resolution);
//! - `flat_plane_gives_ao_one`: flat ground sees the whole sky on the GPU path, every quality,
//!   with and without a coarse field;
//! - `scan_matches_the_cpu`: `scan_ao` against `horizon_scan` for every quality, 16 and 32
//!   directions, near-only and far-field radii, coarse factors 3, 8 and 16, holes of no data,
//!   bands, and a region at the far corner of a 256K grid;
//! - `coarse_path_tiles_on_the_gpu`: rule 3b on the GPU path: context request/4 and request/16,
//!   halo cap 32 and the default cap, 3 x 3 GPU tiles at odd offsets against the GPU whole
//!   (bound 4/255) and against the CPU (2/255); the difference to the full-resolution CPU
//!   result is printed, not gated;
//! - `self_test_probe_runs_the_shader`: GP2's self-test probe passes and does GPU work;
//! - `stale_kernel_is_refused`;
//! - by hand (`--ignored`): `speed_table`.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Instant;
use terrane_core::data::{Data, PortKind};
use terrane_core::eval::backend::BackendTag;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, DEFAULT_HALO_CAP_PX, EvalOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::cost::StaticCost;
use terrane_core::gpu::registry::{AttachError, GpuRegistry};
use terrane_core::gpu::types::{
    ComputePolicy, GpuCtx, GpuExecutor, GpuKernel, GpuKernelSpec, GpuSetup, SelfTest,
};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::FAR_FIELD_TILE_TOL;
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_gpu::executor::WgpuExecutor;
use terrane_gpu_kernels::horizon::{HORIZON_TOL, OCCLUSION_KERNEL, OCCLUSION_KSPEC, scan_ao};
use terrane_light::horizon::{CoarseHeights, HorizonParams, horizon_scan};
use terrane_pack_datamaps::occlusion as node;
use terrane_testkit::cfg::{Tier, tile_layout};
use terrane_testkit::fixtures::{self, Terrain, source_type};
use terrane_testkit::metrics::field_diff;
use terrane_testkit_gpu::faulty::FaultyExecutor;
use terrane_testkit_gpu::parity::{Check, check_gpu_kernels};
use terrane_testkit_gpu::runner;

// ---- harness --------------------------------------------------------------------------------

fn attach_occlusion(k: &mut GpuRegistry) {
    k.attach(&OCCLUSION_KERNEL);
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    fixtures::register(&mut r);
    terrane_pack_datamaps::register(&mut r);
    Arc::new(r)
}

fn engine() -> ParallelExecutor {
    ParallelExecutor::new(Arc::new(Engine::new(registry(), Budget::new(4 << 30))))
}

/// `scan_ao` in one GPU job on the device.
fn gpu_scan(
    exec: &Arc<WgpuExecutor>,
    h: &Field,
    out: Region,
    coarse: Option<&CoarseHeights>,
    hp: &HorizonParams,
) -> Field {
    let mut res = None;
    let mut job = |gx: &mut dyn GpuCtx| {
        res = Some(scan_ao(gx, h, out, coarse, hp)?);
        Ok(())
    };
    exec.run(256 << 20, &mut job).unwrap();
    res.unwrap()
}

/// Max and RMS difference, asserting the plan's tolerance (2/255, no outlier).
fn compare(label: &str, cpu: &Field, gpu: &Field) -> (f32, f32) {
    assert_eq!(cpu.region, gpu.region, "{label}");
    let rep = HORIZON_TOL.compare(cpu.data(), gpu.data(), 1.0);
    assert!(
        rep.pass,
        "{label}: max {:.3e}, rms {:.3e}, {} outliers of {}",
        rep.max_abs, rep.rms, rep.outliers, rep.values
    );
    (rep.max_abs, rep.rms)
}

fn bit_equal(a: &Field, b: &Field) -> usize {
    a.data()
        .iter()
        .zip(b.data())
        .filter(|(x, y)| x.to_bits() == y.to_bits())
        .count()
}

/// Mountains with valleys, pits and a cliff, in metres, at world position `(x, y)` metres.
fn terrain_m(x: f64, y: f64) -> f32 {
    let (s1, _) = fmath::sin_cos64(x * 0.0021 + 0.3);
    let (_, c1) = fmath::sin_cos64(y * 0.0017 - 0.2);
    let (s2, _) = fmath::sin_cos64(x * 0.0093 + y * 0.0061);
    let (s3, c3) = fmath::sin_cos64(x * 0.031 - y * 0.027);
    let cliff = if x + 0.5 * y > 900.0 { 140.0 } else { 0.0 };
    (700.0 * s1 * c1 + 180.0 * s2 + 25.0 * s3 * c3 + cliff + 900.0) as f32
}

/// The terrain sampled at the pixel centres of `r`.
fn terrain(r: Region) -> Field {
    let [x0, y0] = r.world_px();
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        terrain_m(
            (x0 as f64 + f64::from(x) + 0.5) * r.px,
            (y0 as f64 + f64::from(y) + 0.5) * r.px,
        )
    })
}

/// Holes of no data (NaN) in a field: every pixel where a hash of the world pixel says so.
fn with_holes(mut f: Field, every: i64) -> Field {
    let [x0, y0] = f.region.world_px();
    let (w, h) = (f.region.w, f.region.h);
    for y in 0..h {
        for x in 0..w {
            let wx = x0 + i64::from(x);
            let wy = y0 + i64::from(y);
            if (wx * 7 + wy * 13).rem_euclid(every) == 0 && (wx / 5 + wy / 3) % 2 == 0 {
                f.set(x, y, 0, f32::NAN);
            }
        }
    }
    f
}

/// One direct case: the CPU scan and the GPU scan of `out` with a halo of `halo` px.
struct Case {
    label: &'static str,
    out: Region,
    radius_m: f64,
    q: terrane_core::ctx::Quality,
    high: bool,
    halo: u32,
    /// Coarse pixel size as a multiple of the fine one; 0 = no coarse field.
    factor: i64,
    holes: bool,
}

impl Case {
    fn params(&self) -> HorizonParams {
        let hp = HorizonParams::for_quality(self.q, self.radius_m);
        let hp = if self.high { hp.high() } else { hp };
        hp.with_halo(self.halo)
    }

    fn fields(&self) -> (Field, Option<CoarseHeights>) {
        let fine = terrain(self.out.expand_px(self.halo));
        let fine = if self.holes {
            with_holes(fine, 11)
        } else {
            fine
        };
        if self.factor == 0 {
            return (fine, None);
        }
        let cpx = self.out.px * self.factor as f64;
        let [ox, oy] = self.out.world_px();
        let reach = (self.radius_m / cpx).ceil() as i64 + 8;
        let cr = Region::on_grid(
            cpx,
            ox.div_euclid(self.factor) - reach,
            oy.div_euclid(self.factor) - reach,
            (2 * reach) as u32 + self.out.w / self.factor as u32 + 2,
            (2 * reach) as u32 + self.out.h / self.factor as u32 + 2,
        );
        let coarse = terrain(cr);
        let coarse = if self.holes {
            with_holes(coarse, 17)
        } else {
            coarse
        };
        (fine, Some(CoarseHeights::new(&coarse).unwrap()))
    }
}

/// A strict, GPU-preferred setup with the occlusion kernel on a fresh wrapper of the device.
fn gpu_setup(exec: &Arc<WgpuExecutor>) -> (Arc<FaultyExecutor>, GpuSetup) {
    let mut k = GpuRegistry::for_nodes(&registry());
    k.attach(&OCCLUSION_KERNEL);
    assert!(k.problems().is_empty(), "{:?}", k.problems());
    let fx = Arc::new(FaultyExecutor::new(exec.clone()).with_selftest(SelfTest::Passed));
    let setup = GpuSetup::new(
        fx.clone(),
        Arc::new(k),
        ComputePolicy::GpuPreferred,
        Arc::new(StaticCost),
    )
    .with_strict(true);
    (fx, setup)
}

/// Ridges (testkit fixture) into Occlusion with `radius_m`.
fn graph(radius_m: f64) -> (GraphSnapshot, NodeId) {
    let mut g = GraphDoc::new();
    let mut s = NodeDoc::new(source_type(PortKind::Height));
    s.params
        .set("variant", ParamValue::Int(Terrain::Ridges.variant()));
    s.params.set("salt", ParamValue::Int(3));
    let sid = g.add_node(s);
    let mut o = NodeDoc::new("datamaps.occlusion");
    o.params = Params::defaults(node::SPEC.params).with("radius", ParamValue::Float(radius_m));
    let oid = g.add_node(o);
    g.connect(Edge {
        from: PortRef::new(sid, "out"),
        to: PortRef::new(oid, "height"),
        slot: 0,
    })
    .unwrap();
    (GraphSnapshot::new(g, 0), oid)
}

fn opts(context: u32, halo_cap: u32, compute: Option<GpuSetup>) -> EvalOpts {
    EvalOpts {
        world: WorldInfo::default(),
        threads: runner::eval_threads(),
        halo_cap_px: halo_cap,
        compute,
        ..EvalOpts::build(context)
    }
}

/// One request of the occlusion mask; with a GPU setup it must have run on the GPU.
fn eval(g: &GraphSnapshot, id: NodeId, r: Region, o: &EvalOpts, gpu: bool) -> Field {
    let out = engine().evaluate(g, &PortRef::new(id, "mask"), r, o, &CancelToken::new());
    if gpu {
        let tags = out.exec.backends.get(&id).cloned().unwrap_or_default();
        assert!(
            !tags.is_empty() && tags.iter().all(BackendTag::is_gpu),
            "not on the GPU: {tags:?}"
        );
        assert!(out.report.gpu_notices.is_empty());
    }
    match out.result.unwrap() {
        Data::Field(f) => f.as_ref().clone(),
        other => panic!("not a field: {other:?}"),
    }
}

/// The tiles of `r` (3 x 3, odd cuts) evaluated one by one and pasted.
fn eval_tiled(g: &GraphSnapshot, id: NodeId, r: Region, o: &EvalOpts) -> Field {
    let mut acc = Field::new(FieldKind::Mask, r);
    for t in tile_layout(&r) {
        acc.paste(&eval(g, id, t, o, true)).unwrap();
    }
    acc
}

// ---- tests ----------------------------------------------------------------------------------

/// Rule 12 through the testkit runner (all ten checks, tier from `TERRANE_TIER`).
#[test]
fn rule_12() {
    let report = check_gpu_kernels(
        terrane_pack_datamaps::register,
        attach_occlusion,
        Tier::from_env(),
    );
    println!("{}", report.summary());
    if let Some(why) = &report.skipped {
        println!("skipped: {why}");
        return;
    }
    report.assert_ok();
    let k = report
        .kernels
        .iter()
        .find(|k| k.type_id == "datamaps.occlusion")
        .expect("datamaps.occlusion checked");
    for c in Check::ALL {
        assert!(k.passed(c), "{c:?}:\n{}", k.summary());
    }
}

#[test]
fn flat_plane_gives_ao_one() {
    use terrane_core::ctx::Quality;
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let out = Region::on_grid(8.0, -21, 37, 70, 45);
    let fine = Field::filled(FieldKind::Height, out.expand_px(256), 431.5);
    let cr = Region::on_grid(64.0, -300, -300, 600, 600);
    let coarse = CoarseHeights::new(&Field::filled(FieldKind::Height, cr, 431.5)).unwrap();
    for q in [Quality::Draft, Quality::Preview, Quality::Final] {
        for (c, radius) in [(None, 900.0), (Some(&coarse), 20_000.0)] {
            let hp = HorizonParams::for_quality(q, radius).with_halo(256);
            let ao = gpu_scan(&exec, &fine, out, c, &hp);
            assert!(
                ao.data().iter().all(|v| *v == 1.0),
                "{q:?}, coarse {}",
                c.is_some()
            );
        }
    }
}

#[test]
fn scan_matches_the_cpu() {
    use terrane_core::ctx::Quality::{Draft, Final, Preview};
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let far = (1i64 << 18) - 70;
    let cases = [
        Case {
            label: "final, near only",
            out: Region::on_grid(4.0, -13, 7, 97, 83),
            radius_m: 240.0,
            q: Final,
            high: false,
            halo: 256,
            factor: 0,
            holes: false,
        },
        Case {
            label: "preview, far field, coarse x8",
            out: Region::on_grid(4.0, 33, -41, 120, 77),
            radius_m: 6000.0,
            q: Preview,
            high: false,
            halo: 256,
            factor: 8,
            holes: false,
        },
        Case {
            label: "draft, 32 directions, coarse x3, halo 32",
            out: Region::on_grid(10.0, -5, -9, 81, 64),
            radius_m: 20_000.0,
            q: Draft,
            high: true,
            halo: 32,
            factor: 3,
            holes: false,
        },
        Case {
            label: "final, 32 directions, coarse x16, holes",
            out: Region::on_grid(5.0, 3, 1, 64, 71),
            radius_m: 9000.0,
            q: Final,
            high: true,
            halo: 128,
            factor: 16,
            holes: true,
        },
        Case {
            label: "preview, far corner of a 256K grid",
            out: Region::on_grid(1.0, far, far, 64, 64),
            radius_m: 2000.0,
            q: Preview,
            high: false,
            halo: 256,
            factor: 16,
            holes: false,
        },
        Case {
            label: "final, several bands",
            out: Region::on_grid(2.0, 1, 3, 900, 1300),
            radius_m: 100.0,
            q: Final,
            high: false,
            halo: 64,
            factor: 0,
            holes: false,
        },
    ];
    let mut worst = 0.0f32;
    for c in &cases {
        let hp = c.params();
        let (fine, coarse) = c.fields();
        let t = Instant::now();
        let cpu = horizon_scan(&fine, c.out, coarse.as_ref(), &hp, None)
            .unwrap()
            .ao;
        let t_cpu = t.elapsed();
        let t = Instant::now();
        let gpu = gpu_scan(&exec, &fine, c.out, coarse.as_ref(), &hp);
        let t_gpu = t.elapsed();
        assert_eq!(gpu.kind, cpu.kind);
        assert_eq!(gpu.unit, cpu.unit);
        let (max, rms) = compare(c.label, &cpu, &gpu);
        println!(
            "{}: max {max:.2e}, rms {rms:.2e}, {} of {} bit-equal (CPU {t_cpu:.2?}, lavapipe {t_gpu:.2?})",
            c.label,
            bit_equal(&cpu, &gpu),
            cpu.data().len()
        );
        worst = worst.max(max);
    }
    println!("worst: {worst:.2e} ({:.2} / 255)", worst * 255.0);
}

/// Rule 3b on the GPU path, and the difference to the full-resolution CPU result (reported).
#[test]
fn coarse_path_tiles_on_the_gpu() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    const SIZE: u32 = 256;
    let grid_res = 2 * SIZE;
    let world = WorldInfo::default();
    let px = world.px_for_res(grid_res);
    let [gx, gy] = world.grid_region(grid_res).world_px();
    let r = Region::on_grid(
        px,
        gx + i64::from((SIZE / 2) | 1),
        gy + i64::from((SIZE / 3) | 1),
        SIZE,
        SIZE,
    );
    // a radius of about 12 km reaches far beyond the halo at this pixel size
    let radius = 400.0 * px;
    let (g, id) = graph(radius);
    let full = eval(&g, id, r, &opts(grid_res, DEFAULT_HALO_CAP_PX, None), false);
    for cap in [32, DEFAULT_HALO_CAP_PX] {
        for ctx in [grid_res / 4, grid_res / 16] {
            let label = format!("context {ctx}, halo cap {cap}");
            let (_fx, setup) = gpu_setup(&exec);
            let o = opts(ctx, cap, Some(setup));
            let whole = eval(&g, id, r, &o, true);
            let tiled = eval_tiled(&g, id, r, &o);
            let d = field_diff(&whole, &tiled).unwrap();
            assert!(
                d.within(FAR_FIELD_TILE_TOL),
                "{label}: tiles against whole {:.3e}, bound {:e}",
                d.max_abs,
                FAR_FIELD_TILE_TOL
            );
            let cpu = eval(&g, id, r, &opts(ctx, cap, None), false);
            let (max, rms) = compare(&label, &cpu, &whole);
            let acc = field_diff(&full, &whole).unwrap();
            println!(
                "{label}: GPU tiles vs GPU whole max {:.2e}; GPU vs CPU max {max:.2e} rms {rms:.2e}; \
                 vs full-resolution CPU (reported) max {:.2e} rms {:.2e}",
                d.max_abs, acc.max_abs, acc.rms
            );
        }
    }
}

/// GP2's self-test probe of the kernel passes and really runs the shader.
#[test]
fn self_test_probe_runs_the_shader() {
    use terrane_gpu::selftest::{Outcome, PROBE_SIDE, probe};
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let fx = Arc::new(FaultyExecutor::new(exec.clone()));
    let dynx: Arc<dyn GpuExecutor> = fx.clone();
    let r = probe(&dynx, &node::Occlusion, &OCCLUSION_KERNEL, PROBE_SIDE);
    println!(
        "{:?}: {} (max {:.2e})",
        r.outcome, r.record.detail, r.record.max_abs
    );
    assert_eq!(r.outcome, Outcome::Passed, "{}", r.record.detail);
    let recs = fx.records();
    assert!(!recs.is_empty() && recs.iter().all(|j| j.did_gpu_work()));
}

#[test]
fn stale_kernel_is_refused() {
    static STALE: GpuKernelSpec = GpuKernelSpec {
        for_impl_version: 99,
        ..OCCLUSION_KSPEC
    };
    struct Stale;
    impl GpuKernel for Stale {
        fn spec(&self) -> &'static GpuKernelSpec {
            &STALE
        }
        fn eval(
            &self,
            ctx: &mut terrane_core::ctx::EvalCtx,
            gx: &mut dyn GpuCtx,
        ) -> Result<(), terrane_core::gpu::types::GpuError> {
            OCCLUSION_KERNEL.eval(ctx, gx)
        }
    }
    static K: Stale = Stale;
    let mut reg = GpuRegistry::for_nodes(&registry());
    assert!(matches!(reg.try_attach(&K), Err(AttachError::Stale(_))));
    assert!(reg.try_attach(&OCCLUSION_KERNEL).is_ok());
}

/// Speed on lavapipe against the CPU scan (estimates; lavapipe runs on the same CPU cores).
#[test]
#[ignore = "by hand: speed table"]
fn speed_table() {
    use terrane_core::ctx::Quality::{Final, Preview};
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    for (q, n) in [(Preview, 1024u32), (Final, 1024)] {
        let c = Case {
            label: "speed",
            out: Region::on_grid(8.0, 0, 0, n, n),
            radius_m: 6000.0,
            q,
            high: false,
            halo: 256,
            factor: 4,
            holes: false,
        };
        let hp = c.params();
        let (fine, coarse) = c.fields();
        // compile the pipelines first
        let _ = gpu_scan(
            &exec,
            &fine,
            Region::on_grid(8.0, 0, 0, 16, 16),
            coarse.as_ref(),
            &hp,
        );
        let t = Instant::now();
        let cpu = horizon_scan(&fine, c.out, coarse.as_ref(), &hp, None)
            .unwrap()
            .ao;
        let t_cpu = t.elapsed();
        let t = Instant::now();
        let gpu = gpu_scan(&exec, &fine, c.out, coarse.as_ref(), &hp);
        let t_gpu = t.elapsed();
        compare("speed", &cpu, &gpu);
        let px = f64::from(n) * f64::from(n);
        println!(
            "{q:?} {n} px, radius 6 km, 8 m: CPU {:.0} ns/px, lavapipe {:.0} ns/px",
            t_cpu.as_nanos() as f64 / px,
            t_gpu.as_nanos() as f64 / px
        );
    }
}
