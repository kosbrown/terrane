//! GP8: the GPU kernel of `datamaps.sun_shadow` (a march toward the sun) against the CPU sun
//! sweep (`terrane_light::sun_sweep`, through pack datamaps), on the shared test device
//! (lavapipe here). Run (one process, one device):
//!
//! `tools/agent-env.sh GP8 gpu -- cargo test -p terrane-gpu-kernels --test sun_shadow_parity -- --test-threads=1`
//!
//! - `rule_12`: every check of rule 12 (terrane-testkit-gpu) for the kernel, tier from
//!   `TERRANE_TIER` (strict mode; within the far-field bound 4/255 of the CPU at the same
//!   context resolution);
//! - `flat_ground_is_lit` and `sun_below_the_horizon_is_dark` on the GPU path;
//! - `wall_shadow_length_within_one_pixel`: the analytic shadow length of a wall, GPU path;
//! - `march_matches_the_cpu`: `sun_lit` against `sun_shadow` for many suns, soft and hard
//!   edges, windows with and without the coarse seed, holes of no data, bands of rows and of
//!   columns (a wide output with a diagonal sun), and a region at the far corner of a 256K
//!   grid (the difference is printed);
//! - `coarse_path_tiles_on_the_gpu`: rule 3b on the GPU path (context request/4 and /16, halo
//!   cap 32 and the default), 3 x 3 GPU tiles against the GPU whole, the GPU against the CPU,
//!   and the difference to the full-resolution CPU result (printed, not gated);
//! - `self_test_probe_runs_the_shader`: GP2's self-test probe passes and does GPU work;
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
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{ComputePolicy, GpuCtx, GpuExecutor, GpuSetup, SelfTest};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::FAR_FIELD_TILE_TOL;
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_gpu::executor::WgpuExecutor;
use terrane_gpu_kernels::sun_shadow::{SHADOW_TOL, SUN_SHADOW_KERNEL, sun_lit};
use terrane_light::sun_pos::SunDir;
use terrane_light::sun_sweep::{CoarseShadow, SunShadowParams, sun_shadow};
use terrane_pack_datamaps::sun_shadow as node;
use terrane_testkit::cfg::{Tier, tile_layout};
use terrane_testkit::fixtures::{self, Terrain, source_type};
use terrane_testkit::metrics::field_diff;
use terrane_testkit_gpu::faulty::FaultyExecutor;
use terrane_testkit_gpu::parity::{Check, check_gpu_kernels};
use terrane_testkit_gpu::runner;

// ---- harness --------------------------------------------------------------------------------

fn attach_sun_shadow(k: &mut GpuRegistry) {
    k.attach(&SUN_SHADOW_KERNEL);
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

/// `sun_lit` in one GPU job on the device.
fn gpu_lit(
    exec: &Arc<WgpuExecutor>,
    h: &Field,
    out: Region,
    coarse: Option<&CoarseShadow>,
    p: &SunShadowParams,
) -> Field {
    let mut res = None;
    let mut job = |gx: &mut dyn GpuCtx| {
        res = Some(sun_lit(gx, h, out, coarse, p)?);
        Ok(())
    };
    exec.run(256 << 20, &mut job).unwrap();
    res.unwrap()
}

/// Max, RMS and outliers of the difference, asserting the kernel's tolerance.
fn compare(label: &str, cpu: &Field, gpu: &Field) -> (f32, f32, u64) {
    assert_eq!(cpu.region, gpu.region, "{label}");
    let rep = SHADOW_TOL.compare(cpu.data(), gpu.data(), 1.0);
    assert!(
        rep.pass,
        "{label}: max {:.3e}, rms {:.3e}, {} outliers of {}",
        rep.max_abs, rep.rms, rep.outliers, rep.values
    );
    (rep.max_abs, rep.rms, rep.outliers)
}

fn bit_equal(a: &Field, b: &Field) -> usize {
    a.data()
        .iter()
        .zip(b.data())
        .filter(|(x, y)| x.to_bits() == y.to_bits())
        .count()
}

/// Mountains with valleys and a cliff, in metres, at world position `(x, y)` metres.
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

/// Holes of no data (NaN) where a hash of the world pixel says so.
fn with_holes(mut f: Field, every: i64) -> Field {
    let [x0, y0] = f.region.world_px();
    for y in 0..f.region.h {
        for x in 0..f.region.w {
            let wx = x0 + i64::from(x);
            let wy = y0 + i64::from(y);
            if (wx * 7 + wy * 13).rem_euclid(every) == 0 && (wx / 5 + wy / 3) % 2 == 0 {
                f.set(x, y, 0, f32::NAN);
            }
        }
    }
    f
}

/// One direct case: the CPU sweep and the GPU march of `out` with a halo of `halo` px.
struct Case {
    label: &'static str,
    out: Region,
    sun: SunDir,
    softness: f64,
    /// Halo in pixels; 0 = the whole field with an unlimited window.
    halo: u32,
    /// Coarse pixel size as a multiple of the fine one; 0 = no coarse sweep.
    factor: i64,
    holes: bool,
}

impl Case {
    fn params(&self) -> SunShadowParams {
        let p = SunShadowParams {
            disc_radius_deg: self.softness,
            ..SunShadowParams::new(self.sun)
        };
        if self.halo == 0 {
            p
        } else {
            p.with_halo(self.halo)
        }
    }

    fn fields(&self) -> (Field, Option<CoarseShadow>) {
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
        let reach = 160i64;
        let cr = Region::on_grid(
            cpx,
            ox.div_euclid(self.factor) - reach,
            oy.div_euclid(self.factor) - reach,
            (2 * reach) as u32 + self.out.w / self.factor as u32 + 2,
            (2 * reach) as u32 + self.out.h / self.factor as u32 + 2,
        );
        let coarse = terrain(cr);
        let cs = CoarseShadow::compute(&coarse, self.sun, self.softness, None).unwrap();
        (fine, Some(cs))
    }
}

fn gpu_setup(exec: &Arc<WgpuExecutor>) -> (Arc<FaultyExecutor>, GpuSetup) {
    let mut k = GpuRegistry::for_nodes(&registry());
    k.attach(&SUN_SHADOW_KERNEL);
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

/// Ridges (testkit fixture) into Sun Shadow with a low sun.
fn graph() -> (GraphSnapshot, NodeId) {
    let mut g = GraphDoc::new();
    let mut s = NodeDoc::new(source_type(PortKind::Height));
    s.params
        .set("variant", ParamValue::Int(Terrain::Ridges.variant()));
    s.params.set("salt", ParamValue::Int(3));
    let sid = g.add_node(s);
    let mut o = NodeDoc::new("datamaps.sun_shadow");
    o.params = Params::defaults(node::SPEC.params)
        .with("azimuth", ParamValue::Angle(250.0))
        .with("elevation", ParamValue::Float(6.0));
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

/// One request of the lit mask; with a GPU setup it must have run on the GPU.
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
        attach_sun_shadow,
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
        .find(|k| k.type_id == "datamaps.sun_shadow")
        .expect("datamaps.sun_shadow checked");
    for c in Check::ALL {
        assert!(k.passed(c), "{c:?}:\n{}", k.summary());
    }
}

#[test]
fn flat_ground_is_lit() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let out = Region::on_grid(5.0, -7, 3, 64, 48);
    let h = Field::filled(FieldKind::Height, out.expand_px(64), 100.0);
    for az in [0.0, 33.0, 90.0, 135.0, 271.0] {
        let p = SunShadowParams::new(SunDir::new(az, 20.0)).with_halo(64);
        let lit = gpu_lit(&exec, &h, out, None, &p);
        assert!(lit.data().iter().all(|&v| v == 1.0), "az {az}");
    }
}

#[test]
fn sun_below_the_horizon_is_dark() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let out = Region::on_grid(5.0, 0, 0, 16, 16);
    let h = Field::filled(FieldKind::Height, out.expand_px(16), 0.0);
    let p = SunShadowParams::new(SunDir::new(90.0, -5.0)).with_halo(16);
    let lit = gpu_lit(&exec, &h, out, None, &p);
    assert!(lit.data().iter().all(|&v| v == 0.0));
}

#[test]
fn wall_shadow_length_within_one_pixel() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    // a wall 30 m high and 4 px thick running north-south, sun in the west: the shadow reaches
    // 30 / tan(e) metres east of the wall (the CPU test of terrane_light::sun_sweep)
    let px = 2.0;
    let r = Region::on_grid(px, 11, -5, 200, 40);
    let wall_h = 30.0f32;
    let f = Field::from_fn(FieldKind::Height, r, |x, _, _| {
        if (20..24).contains(&x) { wall_h } else { 0.0 }
    });
    for el in [10.0f64, 20.0, 35.0, 60.0] {
        for (label, p) in [
            (
                "unlimited window",
                SunShadowParams::new(SunDir::new(270.0, el)),
            ),
            (
                "window of the node",
                SunShadowParams::new(SunDir::new(270.0, el)).with_halo(256),
            ),
        ] {
            let lit = gpu_lit(&exec, &f, r, None, &p);
            let expect = f64::from(wall_h) / (fmath::tan64(fmath::to_radians64(el)) * px);
            for y in 2..38 {
                let n = (24..200)
                    .take_while(|x| lit.get(*x, y, 0).unwrap() < 0.5)
                    .count();
                assert!(
                    (n as f64 - expect).abs() <= 1.0,
                    "{label}, el {el}: {n} px, expected {expect:.2}"
                );
            }
            assert_eq!(lit.get(10, 20, 0), Some(1.0));
            assert_eq!(lit.get(22, 20, 0), Some(1.0));
            println!("el {el}, {label}: shadow {expect:.2} px, within 1 px on every row");
        }
    }
}

#[test]
fn march_matches_the_cpu() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let far = (1i64 << 18) - 70;
    let case = |label, out, az, el, softness, halo, factor, holes| Case {
        label,
        out,
        sun: SunDir::new(az, el),
        softness,
        halo,
        factor,
        holes,
    };
    let cases = [
        case(
            "soft, south-west, node window",
            Region::on_grid(4.0, -13, 7, 97, 83),
            225.0,
            12.0,
            0.267,
            256,
            0,
            false,
        ),
        case(
            "hard edges, north",
            Region::on_grid(8.0, 33, -41, 120, 77),
            0.0,
            8.0,
            0.0,
            128,
            0,
            false,
        ),
        case(
            "wide disc, east, coarse seed x4",
            Region::on_grid(16.0, -5, -9, 81, 64),
            93.0,
            4.0,
            3.0,
            64,
            4,
            false,
        ),
        case(
            "coarse seed x16, holes",
            Region::on_grid(5.0, 3, 1, 64, 71),
            301.0,
            9.0,
            0.267,
            128,
            16,
            true,
        ),
        case(
            "low sun under the horizon limb",
            Region::on_grid(4.0, 0, 0, 64, 64),
            180.0,
            0.1,
            0.267,
            256,
            8,
            false,
        ),
        case(
            "whole field, unlimited window",
            Region::on_grid(10.0, -40, 12, 150, 110),
            47.0,
            15.0,
            0.267,
            0,
            0,
            false,
        ),
        case(
            "far corner of a 256K grid",
            Region::on_grid(1.0, far, far, 64, 64),
            135.0,
            20.0,
            0.267,
            256,
            16,
            false,
        ),
        case(
            "wide output in column blocks",
            Region::on_grid(4.0, -2999, 11, 6000, 300),
            45.0,
            30.0,
            0.267,
            32,
            8,
            false,
        ),
    ];
    let mut worst = 0.0f32;
    let mut outliers = 0u64;
    let mut values = 0usize;
    for c in &cases {
        let p = c.params();
        let (fine, coarse) = c.fields();
        let t = Instant::now();
        let cpu = sun_shadow(&fine, c.out, coarse.as_ref(), &p, None).unwrap();
        let t_cpu = t.elapsed();
        let t = Instant::now();
        let gpu = gpu_lit(&exec, &fine, c.out, coarse.as_ref(), &p);
        let t_gpu = t.elapsed();
        assert_eq!((gpu.kind, gpu.unit), (cpu.kind, cpu.unit));
        let (max, rms, n) = compare(c.label, &cpu, &gpu);
        println!(
            "{}: max {max:.2e}, rms {rms:.2e}, {n} outliers, {} of {} bit-equal (CPU {t_cpu:.2?}, lavapipe {t_gpu:.2?})",
            c.label,
            bit_equal(&cpu, &gpu),
            cpu.data().len()
        );
        worst = worst.max(max);
        outliers += n;
        values += cpu.data().len();
    }
    println!(
        "worst: {worst:.2e} ({:.2} / 255), outliers {outliers} of {values}",
        worst * 255.0
    );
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
    let (g, id) = graph();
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
            let (max, rms, n) = compare(&label, &cpu, &whole);
            let acc = field_diff(&full, &whole).unwrap();
            println!(
                "{label}: GPU tiles vs GPU whole max {:.2e}; GPU vs CPU max {max:.2e} rms {rms:.2e} \
                 ({n} outliers); vs full-resolution CPU (reported) max {:.2e} rms {:.2e}",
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
    let r = probe(&dynx, &node::SunShadow, &SUN_SHADOW_KERNEL, PROBE_SIDE);
    println!(
        "{:?}: {} (max {:.2e}, {} outliers)",
        r.outcome, r.record.detail, r.record.max_abs, r.record.outliers
    );
    assert_eq!(r.outcome, Outcome::Passed, "{}", r.record.detail);
    let recs = fx.records();
    assert!(!recs.is_empty() && recs.iter().all(|j| j.did_gpu_work()));
}

/// Speed on lavapipe against the CPU sweep (estimates; lavapipe runs on the same CPU cores).
#[test]
#[ignore = "by hand: speed table"]
fn speed_table() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    for (n, el) in [(512u32, 20.0), (1024, 20.0), (1024, 5.0)] {
        let c = Case {
            label: "speed",
            out: Region::on_grid(8.0, 0, 0, n, n),
            sun: SunDir::new(225.0, el),
            softness: 0.267,
            halo: 256,
            factor: 4,
            holes: false,
        };
        let p = c.params();
        let (fine, coarse) = c.fields();
        // compile the pipelines first
        let _ = gpu_lit(&exec, &fine, c.out, coarse.as_ref(), &p);
        let t = Instant::now();
        let gpu = gpu_lit(&exec, &fine, c.out, coarse.as_ref(), &p);
        let t_gpu = t.elapsed();
        let t = Instant::now();
        let cpu = sun_shadow(&fine, c.out, coarse.as_ref(), &p, None).unwrap();
        let t_cpu = t.elapsed();
        let px = f64::from(n * n);
        println!(
            "{n} px, elevation {el}: lavapipe {:.0} ns/px, CPU {:.0} ns/px",
            t_gpu.as_nanos() as f64 / px,
            t_cpu.as_nanos() as f64 / px
        );
        compare("speed", &cpu, &gpu);
    }
}
