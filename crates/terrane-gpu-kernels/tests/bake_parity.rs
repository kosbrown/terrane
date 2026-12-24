//! GP8: the GPU kernel of `render.light_bake` (horizon scan of GP5 with the bent normal, the
//! sun march and the bounce gather on the GPU) against the CPU bake (`terrane_light::bake`,
//! through pack render), on the shared test device (lavapipe here). Run (one process, one
//! device):
//!
//! `tools/agent-env.sh GP8 gpu -- cargo test -p terrane-gpu-kernels --test bake_parity -- --test-threads=1`
//!
//! - `rule_12`: every check of rule 12 (terrane-testkit-gpu) for the kernel, tier from
//!   `TERRANE_TIER` (strict mode; within the far-field bound 4/255 of the CPU at the same
//!   context resolution);
//! - `bake_matches_the_cpu`: `bake_gpu` against `bake` for every quality, zero, one and two
//!   bounces, an albedo, the coarse fields, holes of no data and a region at the far corner of
//!   a 256K grid (the difference of every pass is printed);
//! - `passes_sum_to_combined`: on the GPU path `combined` is `direct + sky + bounce`, bit for
//!   bit;
//! - `wall_shadow_length_within_one_pixel`: the analytic shadow length of a wall in the bake's
//!   `shadow`, GPU path;
//! - `coarse_path_tiles_on_the_gpu`: rule 3b on the GPU path (context request/4 and /16, halo
//!   cap 32 and the default), 3 x 3 GPU tiles against the GPU whole, the GPU against the CPU,
//!   and the difference to the full-resolution CPU result (printed, not gated);
//! - `self_test_probe_runs_the_shader`: GP2's self-test probe passes and does GPU work;
//! - by hand (`--ignored`): `speed_table`.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Instant;
use terrane_core::ctx::Quality;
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
use terrane_gpu_kernels::bake::{BAKE_TOL, LIGHT_BAKE_KERNEL, Settings, bake_gpu};
use terrane_light::bake::{BakeInputs, BakeOutput, BakeSettings, SkyLight, bake};
use terrane_light::horizon::CoarseHeights;
use terrane_light::sun_sweep::CoarseShadow;
use terrane_pack_render::light_bake as node;
use terrane_testkit::cfg::{Tier, tile_layout};
use terrane_testkit::fixtures::{self, Terrain, source_type};
use terrane_testkit::metrics::field_diff;
use terrane_testkit_gpu::faulty::FaultyExecutor;
use terrane_testkit_gpu::parity::{Check, check_gpu_kernels};
use terrane_testkit_gpu::runner;

// ---- harness --------------------------------------------------------------------------------

fn attach_light_bake(k: &mut GpuRegistry) {
    k.attach(&LIGHT_BAKE_KERNEL);
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    fixtures::register(&mut r);
    terrane_pack_render::register(&mut r);
    Arc::new(r)
}

fn engine() -> ParallelExecutor {
    ParallelExecutor::new(Arc::new(Engine::new(registry(), Budget::new(4 << 30))))
}

/// The passes of a bake, by name.
fn passes(o: &BakeOutput) -> [(&'static str, &Field); 7] {
    [
        ("combined", &o.combined),
        ("direct", &o.direct),
        ("sky", &o.sky),
        ("bounce", &o.bounce),
        ("shadow", &o.shadow),
        ("ao", &o.ao),
        ("normal", &o.normal),
    ]
}

/// `bake_gpu` in one GPU job on the device.
fn gpu_bake(
    exec: &Arc<WgpuExecutor>,
    inputs: &BakeInputs,
    out: Region,
    s: &BakeSettings,
) -> BakeOutput {
    let mut res = None;
    let mut job = |gx: &mut dyn GpuCtx| {
        res = Some(bake_gpu(gx, inputs, out, s)?);
        Ok(())
    };
    exec.run(512 << 20, &mut job).unwrap();
    res.unwrap()
}

/// Largest max and RMS over the passes and the sum of the outliers, asserting the kernel's
/// tolerance for every pass.
fn compare(label: &str, cpu: &BakeOutput, gpu: &BakeOutput) -> (f32, f32, u64) {
    let (mut max, mut rms, mut outliers) = (0.0f32, 0.0f32, 0u64);
    for ((name, c), (_, g)) in passes(cpu).into_iter().zip(passes(gpu)) {
        assert_eq!(c.region, g.region, "{label}: {name}");
        assert_eq!(
            (c.kind, c.channels),
            (g.kind, g.channels),
            "{label}: {name}"
        );
        // no data (NaN, holes) must be no data on both sides; it is left out of the numbers
        let both = |f: &Field, o: &Field| -> Vec<f32> {
            f.data()
                .iter()
                .zip(o.data())
                .map(|(v, w)| {
                    assert_eq!(v.is_nan(), w.is_nan(), "{label}: {name}: no data differs");
                    if v.is_nan() { 0.0 } else { *v }
                })
                .collect()
        };
        let rep = BAKE_TOL.compare(&both(c, g), &both(g, c), 1.0);
        assert!(
            rep.pass,
            "{label}: {name}: max {:.3e}, rms {:.3e}, {} outliers of {}",
            rep.max_abs, rep.rms, rep.outliers, rep.values
        );
        max = max.max(rep.max_abs);
        rms = rms.max(rep.rms);
        outliers += rep.outliers;
    }
    (max, rms, outliers)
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

/// A colourful albedo (RGBA) on `r`, from the world pixel.
fn albedo(r: Region) -> Field {
    let [x0, y0] = r.world_px();
    let mut f = Field::new(FieldKind::Color, r);
    for y in 0..r.h {
        for x in 0..r.w {
            let (wx, wy) = (x0 + i64::from(x), y0 + i64::from(y));
            let v = [
                0.15 + 0.6 * ((wx * 7 + wy * 3).rem_euclid(17) as f32 / 17.0),
                0.2 + 0.5 * ((wx * 5 - wy * 11).rem_euclid(13) as f32 / 13.0),
                0.1 + 0.4 * ((wx + wy).rem_euclid(5) as f32 / 5.0),
                1.0,
            ];
            for (c, v) in v.into_iter().enumerate() {
                f.set(x, y, c as u8, v);
            }
        }
    }
    f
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

/// One direct case: the CPU bake and the GPU bake of `out` with the node's settings and halo.
struct Case {
    label: &'static str,
    out: Region,
    quality: Quality,
    params: Params,
    /// Coarse pixel size as a multiple of the fine one; 0 = no coarse fields.
    factor: i64,
    albedo: bool,
    holes: bool,
}

/// Everything a bake reads, owned.
struct Inputs {
    height: Field,
    albedo: Option<Field>,
    coarse: Option<(CoarseHeights, CoarseShadow)>,
    light: SkyLight,
    settings: BakeSettings,
}

impl Inputs {
    fn bake_inputs(&self) -> BakeInputs<'_> {
        BakeInputs {
            height: &self.height,
            albedo: self.albedo.as_ref(),
            coarse_heights: self.coarse.as_ref().map(|c| &c.0),
            coarse_shadow: self.coarse.as_ref().map(|c| &c.1),
            light: &self.light,
        }
    }
}

impl Case {
    fn inputs(&self) -> Inputs {
        let s = Settings::read(&self.params).unwrap();
        let px = self.out.px;
        let halo = s.halo_px(px);
        let settings = s.bake_settings(self.quality, px, Some(halo)).unwrap();
        let height = terrain(self.out.expand_px(halo));
        let height = if self.holes {
            with_holes(height, 11)
        } else {
            height
        };
        let albedo = self
            .albedo
            .then(|| albedo(self.out.expand_px(s.bounce_halo_px(px))));
        let coarse = (self.factor > 0).then(|| {
            let cpx = px * self.factor as f64;
            let [ox, oy] = self.out.world_px();
            let reach = 96i64;
            let cr = Region::on_grid(
                cpx,
                ox.div_euclid(self.factor) - reach,
                oy.div_euclid(self.factor) - reach,
                (2 * reach) as u32 + self.out.w / self.factor as u32 + 2,
                (2 * reach) as u32 + self.out.h / self.factor as u32 + 2,
            );
            let c = terrain(cr);
            let heights = CoarseHeights::new(&c).unwrap();
            let shadow =
                CoarseShadow::compute(heights.heights(), s.sun, s.softness_deg, None).unwrap();
            (heights, shadow)
        });
        Inputs {
            height,
            albedo,
            coarse,
            light: s.sky_light(),
            settings,
        }
    }
}

fn params(azimuth: f64, elevation: f64, bounces: &str) -> Params {
    Params::defaults(node::SPEC.params)
        .with("sun_from", ParamValue::Enum("direction".into()))
        .with("azimuth", ParamValue::Angle(azimuth))
        .with("elevation", ParamValue::Float(elevation))
        .with("bounces", ParamValue::Enum(bounces.into()))
}

fn gpu_setup(exec: &Arc<WgpuExecutor>) -> (Arc<FaultyExecutor>, GpuSetup) {
    let mut k = GpuRegistry::for_nodes(&registry());
    k.attach(&LIGHT_BAKE_KERNEL);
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

/// Ridges (testkit fixture) into Light Bake with a low sun.
fn graph() -> (GraphSnapshot, NodeId) {
    let mut g = GraphDoc::new();
    let mut s = NodeDoc::new(source_type(PortKind::Height));
    s.params
        .set("variant", ParamValue::Int(Terrain::Ridges.variant()));
    s.params.set("salt", ParamValue::Int(3));
    let sid = g.add_node(s);
    let mut o = NodeDoc::new("render.light_bake");
    o.params = params(250.0, 9.0, "one");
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

/// One request of the combined light; with a GPU setup it must have run on the GPU.
fn eval(g: &GraphSnapshot, id: NodeId, r: Region, o: &EvalOpts, gpu: bool) -> Field {
    let out = engine().evaluate(g, &PortRef::new(id, "combined"), r, o, &CancelToken::new());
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
    let mut acc = Field::new(FieldKind::Color, r);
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
        terrane_pack_render::register,
        attach_light_bake,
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
        .find(|k| k.type_id == "render.light_bake")
        .expect("render.light_bake checked");
    for c in Check::ALL {
        assert!(k.passed(c), "{c:?}:\n{}", k.summary());
    }
}

#[test]
fn bake_matches_the_cpu() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let far = (1i64 << 18) - 70;
    let case = |label, out, quality, params, factor, albedo, holes| Case {
        label,
        out,
        quality,
        params,
        factor,
        albedo,
        holes,
    };
    let cases = [
        case(
            "Preview, one bounce",
            Region::on_grid(8.0, -13, 7, 97, 83),
            Quality::Preview,
            params(225.0, 12.0, "one"),
            0,
            false,
            false,
        ),
        case(
            "Final, two bounces, albedo, coarse x4",
            Region::on_grid(16.0, 33, -41, 80, 64),
            Quality::Final,
            params(93.0, 25.0, "two"),
            4,
            true,
            false,
        ),
        case(
            "Draft, no bounce, coarse x16, holes",
            Region::on_grid(5.0, 3, 1, 64, 71),
            Quality::Draft,
            params(301.0, 9.0, "off"),
            16,
            false,
            true,
        ),
        case(
            "low sun, albedo",
            Region::on_grid(4.0, 0, 0, 64, 64),
            Quality::Preview,
            params(180.0, 2.0, "one"),
            8,
            true,
            false,
        ),
        case(
            "far corner of a 256K grid",
            Region::on_grid(1.0, far, far, 64, 64),
            Quality::Preview,
            params(135.0, 20.0, "one"),
            16,
            false,
            false,
        ),
    ];
    let mut worst = 0.0f32;
    let mut outliers = 0u64;
    for c in &cases {
        let inp = c.inputs();
        let t = Instant::now();
        let cpu = bake(&inp.bake_inputs(), c.out, &inp.settings, None).unwrap();
        let t_cpu = t.elapsed();
        let t = Instant::now();
        let gpu = gpu_bake(&exec, &inp.bake_inputs(), c.out, &inp.settings);
        let t_gpu = t.elapsed();
        let (max, rms, n) = compare(c.label, &cpu, &gpu);
        let per_pass: Vec<String> = passes(&cpu)
            .into_iter()
            .zip(passes(&gpu))
            .map(|((name, a), (_, b))| format!("{name} {:.1e}", field_diff(a, b).unwrap().max_abs))
            .collect();
        println!(
            "{}: max {max:.2e}, rms {rms:.2e}, {n} outliers; {} (CPU {t_cpu:.2?}, lavapipe {t_gpu:.2?})",
            c.label,
            per_pass.join(", ")
        );
        worst = worst.max(max);
        outliers += n;
    }
    println!(
        "worst: {worst:.2e} ({:.2} / 255), outliers {outliers}",
        worst * 255.0
    );
}

#[test]
fn passes_sum_to_combined() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    for bounces in ["off", "one", "two"] {
        let c = Case {
            label: "sum",
            out: Region::on_grid(8.0, 5, -3, 48, 40),
            quality: Quality::Preview,
            params: params(200.0, 15.0, bounces),
            factor: 0,
            albedo: true,
            holes: false,
        };
        let inp = c.inputs();
        let o = gpu_bake(&exec, &inp.bake_inputs(), c.out, &inp.settings);
        let rgba = o
            .combined
            .data()
            .chunks_exact(4)
            .zip(o.direct.data().chunks_exact(4))
            .zip(o.sky.data().chunks_exact(4))
            .zip(o.bounce.data().chunks_exact(4));
        for (((sum, d), s), b) in rgba {
            for k in 0..3 {
                assert_eq!(
                    sum[k].to_bits(),
                    (d[k] + s[k] + b[k]).to_bits(),
                    "{bounces}"
                );
            }
            assert_eq!(sum[3], 1.0);
        }
        if bounces == "off" {
            assert!(o.bounce.data().chunks_exact(4).all(|p| p[..3] == [0.0; 3]));
        }
    }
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
        let s = Settings::read(&params(270.0, el, "off")).unwrap();
        let light = s.sky_light();
        let settings = s.bake_settings(Quality::Final, px, None).unwrap();
        let inputs = BakeInputs {
            height: &f,
            albedo: None,
            coarse_heights: None,
            coarse_shadow: None,
            light: &light,
        };
        let o = gpu_bake(&exec, &inputs, r, &settings);
        let expect = f64::from(wall_h) / (fmath::tan64(fmath::to_radians64(el)) * px);
        for y in 2..38 {
            let n = (24..200)
                .take_while(|x| o.shadow.get(*x, y, 0).unwrap() < 0.5)
                .count();
            assert!(
                (n as f64 - expect).abs() <= 1.0,
                "el {el}: {n} px, expected {expect:.2}"
            );
        }
        assert_eq!(o.shadow.get(10, 20, 0), Some(1.0));
        println!("el {el}: shadow {expect:.2} px, within 1 px on every row");
    }
}

/// Rule 3b on the GPU path, and the difference to the full-resolution CPU result (reported).
#[test]
fn coarse_path_tiles_on_the_gpu() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    const SIZE: u32 = 128;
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
            let rep = BAKE_TOL.compare(cpu.data(), whole.data(), 1.0);
            assert!(rep.pass, "{label}: GPU against CPU max {:.3e}", rep.max_abs);
            let acc = field_diff(&full, &whole).unwrap();
            println!(
                "{label}: GPU tiles vs GPU whole max {:.2e}; GPU vs CPU max {:.2e} rms {:.2e} \
                 ({} outliers); vs full-resolution CPU (reported) max {:.2e} rms {:.2e}",
                d.max_abs, rep.max_abs, rep.rms, rep.outliers, acc.max_abs, acc.rms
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
    let r = probe(&dynx, &node::LightBake, &LIGHT_BAKE_KERNEL, PROBE_SIDE);
    println!(
        "{:?}: {} (max {:.2e}, {} outliers)",
        r.outcome, r.record.detail, r.record.max_abs, r.record.outliers
    );
    assert_eq!(r.outcome, Outcome::Passed, "{}", r.record.detail);
    let recs = fx.records();
    assert!(!recs.is_empty() && recs.iter().all(|j| j.did_gpu_work()));
}

/// Speed on lavapipe against the CPU bake (estimates; lavapipe runs on the same CPU cores).
#[test]
#[ignore = "by hand: speed table"]
fn speed_table() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    for (n, q) in [
        (256u32, Quality::Preview),
        (512, Quality::Preview),
        (512, Quality::Final),
    ] {
        let c = Case {
            label: "speed",
            out: Region::on_grid(8.0, 0, 0, n, n),
            quality: q,
            params: params(225.0, 20.0, "one"),
            factor: 4,
            albedo: false,
            holes: false,
        };
        let inp = c.inputs();
        // compile the pipelines first
        let _ = gpu_bake(&exec, &inp.bake_inputs(), c.out, &inp.settings);
        let t = Instant::now();
        let gpu = gpu_bake(&exec, &inp.bake_inputs(), c.out, &inp.settings);
        let t_gpu = t.elapsed();
        let t = Instant::now();
        let cpu = bake(&inp.bake_inputs(), c.out, &inp.settings, None).unwrap();
        let t_cpu = t.elapsed();
        let px = f64::from(n * n);
        println!(
            "{n} px, {q:?}: lavapipe {:.0} ns/px, CPU {:.0} ns/px",
            t_gpu.as_nanos() as f64 / px,
            t_cpu.as_nanos() as f64 / px
        );
        compare("speed", &cpu, &gpu);
    }
}
