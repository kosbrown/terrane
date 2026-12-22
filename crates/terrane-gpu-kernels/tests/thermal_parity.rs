//! GP4b: the GPU kernel of `erosion.thermal_erosion` (tile phase) against the CPU reference
//! (pack erosion, N11), on the shared test device (lavapipe here). Run (one process, one
//! device):
//!
//! `tools/agent-env.sh GP4b gpu -- cargo test -p terrane-gpu-kernels --test thermal_parity -- --test-threads=1`
//!
//! - `rule_12`: every check of rule 12 (terrane-testkit-gpu) for the kernel, tier from
//!   `TERRANE_TIER`;
//! - `talus_cone_on_the_gpu`: the CPU kernel's analytic cone test, on the GPU path;
//! - `layers_match_the_cpu_kernel`: the integer kernel on the GPU against `talus::run` for every
//!   mode and mask, exact mass in quanta;
//! - `node_matches_the_cpu`: the node through the engine, CPU against strict GPU, at 4x and 16x
//!   above S, every output and the mass;
//! - `coarse_path_one_refine_level`: rule 3b on the GPU path (context request/4, halo cap 32):
//!   3 x 3 GPU tiles against the GPU whole, and against the CPU;
//! - `cancel_between_batches`: a long run stops at the next checkpoint;
//! - by hand (`--ignored`): `speed_table`.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use terrane_core::data::PortKind;
use terrane_core::eval::backend::BackendTag;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::sched::AtomicCancel;
use terrane_core::field::Field;
use terrane_core::gpu::cost::StaticCost;
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{ComputePolicy, GpuCtx, GpuExecutor, GpuSetup, GpuTol, SelfTest};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::ops::hash::hash_unit;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_gpu::executor::WgpuExecutor;
use terrane_gpu_kernels::thermal::{
    self as k, Cfg, Mode, THERMAL_KERNEL, THERMAL_TOL, Window, relax, relax_layers,
};
use terrane_pack_erosion::talus;
use terrane_pack_erosion::thermal as node;
use terrane_testkit::cfg::Tier;
use terrane_testkit::fixtures::{self, MaskShape, Terrain, source_type};
use terrane_testkit_gpu::faulty::FaultyExecutor;
use terrane_testkit_gpu::parity::{Check, check_gpu_kernels};
use terrane_testkit_gpu::runner;

const OUTPUTS: [&str; 5] = ["height", "debris", "wear", "soil_flow", "masks"];

// ---- harness --------------------------------------------------------------------------------

fn attach_thermal(r: &mut GpuRegistry) {
    r.attach(&THERMAL_KERNEL);
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    fixtures::register(&mut r);
    terrane_pack_erosion::register(&mut r);
    Arc::new(r)
}

fn engine() -> ParallelExecutor {
    ParallelExecutor::new(Arc::new(Engine::new(registry(), Budget::new(4 << 30))))
}

fn span() -> f32 {
    WorldInfo::default().height_span()
}

/// Inputs of a test graph: the terrain, and optional debris, area and removal sources.
#[derive(Clone, Copy, Default)]
struct Inputs {
    debris: bool,
    area: bool,
    removal: bool,
}

/// Thermal Erosion with `p` on a ridged fixture terrain.
fn graph(p: &Params, inp: Inputs) -> (GraphSnapshot, NodeId) {
    let mut g = GraphDoc::new();
    let mut t = NodeDoc::new(node::THERMAL_SPEC.type_id);
    t.params = p.clone();
    let tid = g.add_node(t);
    let mut wire = |kind: PortKind, variant: i64, salt: i64, to: &str| {
        let mut s = NodeDoc::new(source_type(kind));
        s.params.set("variant", ParamValue::Int(variant));
        s.params.set("salt", ParamValue::Int(salt));
        let id = g.add_node(s);
        g.connect(Edge {
            from: PortRef::new(id, "out"),
            to: PortRef::new(tid, to),
            slot: 0,
        })
        .unwrap();
    };
    wire(PortKind::Height, Terrain::Ridges.variant(), 1, "height");
    if inp.debris {
        wire(PortKind::Height, Terrain::Plane.variant(), 2, "debris");
    }
    if inp.area {
        wire(PortKind::Mask, MaskShape::Pattern.variant(), 3, "area");
    }
    if inp.removal {
        wire(PortKind::Mask, MaskShape::Disc.variant(), 4, "removal");
    }
    (GraphSnapshot::new(g, 0), tid)
}

fn opts(context: u32) -> EvalOpts {
    EvalOpts {
        world: WorldInfo::default(),
        threads: runner::eval_threads(),
        ..EvalOpts::build(context)
    }
}

/// A strict, GPU-preferred setup on a fresh wrapper of the shared device.
fn gpu_opts(exec: &Arc<WgpuExecutor>, base: EvalOpts) -> (Arc<FaultyExecutor>, EvalOpts) {
    let mut kr = GpuRegistry::for_nodes(&registry());
    kr.attach(&THERMAL_KERNEL);
    assert!(kr.problems().is_empty(), "{:?}", kr.problems());
    let fx = Arc::new(FaultyExecutor::new(exec.clone()).with_selftest(SelfTest::Passed));
    let setup = GpuSetup::new(
        fx.clone(),
        Arc::new(kr),
        ComputePolicy::GpuPreferred,
        Arc::new(StaticCost),
    )
    .with_strict(true);
    (
        fx,
        EvalOpts {
            compute: Some(setup),
            ..base
        },
    )
}

type Outs = BTreeMap<&'static str, Arc<Field>>;

fn eval(px: &ParallelExecutor, g: &GraphSnapshot, id: NodeId, r: Region, o: &EvalOpts) -> Outs {
    let mut m = Outs::new();
    for p in OUTPUTS {
        let out = px.evaluate(g, &PortRef::new(id, p), r, o, &CancelToken::new());
        assert!(out.report.gpu_notices.is_empty(), "{p}: notice");
        if o.compute.is_some() {
            let tags = out.exec.backends.get(&id).cloned().unwrap_or_default();
            // the prepare step is CPU-tagged; the tile phase must be on the GPU
            if !tags.iter().any(BackendTag::is_gpu) {
                let why = match px.engine().plan(g, &PortRef::new(id, p), r, o) {
                    Ok(plan) => plan
                        .steps_of(id)
                        .filter_map(|(_, s)| s.backend.cpu_reason.as_ref().map(|c| c.to_string()))
                        .collect::<Vec<_>>()
                        .join("; "),
                    Err(e) => format!("planning failed: {e}"),
                };
                panic!("{p}: not on the GPU: {tags:?} ({why})");
            }
        }
        let d = out.result.unwrap();
        match d.as_field() {
            Some(f) => {
                m.insert(p, f.clone());
            }
            None => {
                // the mask set: its maps under `masks/<key>`
                let set = d.as_masks().unwrap();
                assert!(set.get("debris").is_some() && set.get("debris_depth").is_some());
                for (k, f) in &set.maps {
                    let key: &'static str = Box::leak(format!("masks/{k}").into_boxed_str());
                    m.insert(key, f.clone());
                }
            }
        }
    }
    m
}

/// CPU and strict GPU outputs of the node on `r`; asserts that the GPU jobs did GPU work.
fn both(exec: &Arc<WgpuExecutor>, p: &Params, inp: Inputs, r: Region, ctx: u32) -> (Outs, Outs) {
    let (g, id) = graph(p, inp);
    let cpu = eval(&engine(), &g, id, r, &opts(ctx));
    let (fx, o) = gpu_opts(exec, opts(ctx));
    let gpu = eval(&engine(), &g, id, r, &o);
    let recs = fx.records();
    assert!(!recs.is_empty());
    assert!(recs.iter().all(|j| j.did_gpu_work() && j.result.is_ok()));
    (cpu, gpu)
}

struct Diff {
    max: f32,
    rms: f32,
    outliers: u64,
}

fn compare(label: &str, port: &str, cpu: &Field, gpu: &Field) -> Diff {
    assert_eq!(cpu.region, gpu.region, "{label} {port}");
    assert!(gpu.all_finite(), "{label} {port}: not finite");
    let scale = if port == "height" || port == "debris" || port == "masks/debris_depth" {
        span()
    } else {
        1.0
    };
    let rep = THERMAL_TOL.compare(cpu.data(), gpu.data(), scale);
    let d = Diff {
        max: rep.max_abs / scale,
        rms: rep.rms / scale,
        outliers: rep.outliers,
    };
    println!(
        "{label} `{port}`: max {:.2e}, rms {:.2e} of the scale, {} outliers of {}",
        d.max, d.rms, d.outliers, rep.values
    );
    assert!(rep.pass, "{label} `{port}`: outside the tolerance");
    d
}

fn sum(f: &Field) -> f64 {
    f.data().iter().map(|v| f64::from(*v)).sum()
}

fn thermal_params() -> Params {
    Params::defaults(node::THERMAL_SPEC.params)
}

/// The parameter sets of the node tests: label, params, inputs.
fn param_sets() -> Vec<(&'static str, Params, Inputs)> {
    let base = thermal_params()
        .with("iterations", ParamValue::Int(40))
        .with("talus", ParamValue::Angle(20.0));
    vec![
        ("talus mode", base.clone(), Inputs::default()),
        (
            "collapse, anisotropy",
            base.clone()
                .with("mode", ParamValue::Enum("collapse".into()))
                .with("anisotropy", ParamValue::Float(0.8))
                .with("direction", ParamValue::Angle(60.0))
                .with("talus_detail", ParamValue::Int(6)),
            Inputs::default(),
        ),
        (
            "area and removal masks",
            base.clone()
                .with("removal_rate", ParamValue::Float(0.6))
                .with("talus_detail", ParamValue::Int(3)),
            Inputs {
                area: true,
                removal: true,
                ..Inputs::default()
            },
        ),
        (
            "no bedrock erosion, debris input",
            base.clone()
                .with("erode_bedrock", ParamValue::Bool(false))
                .with("talus_detail", ParamValue::Int(5)),
            Inputs {
                debris: true,
                ..Inputs::default()
            },
        ),
        (
            "16 detail steps",
            base.with("talus_detail", ParamValue::Int(16)),
            Inputs::default(),
        ),
    ]
}

/// A cone of `n x n` cells of `px` metres with `slope` (the CPU kernel's test shape).
fn cone(n: usize, px: f64, slope: f64) -> Vec<f32> {
    let c = (n as f64 - 1.0) / 2.0;
    (0..n * n)
        .map(|i| {
            let (x, y) = ((i % n) as f64, (i / n) as f64);
            let r = ((x - c) * (x - c) + (y - c) * (y - c)).sqrt() * px;
            ((c * px - r).max(0.0) * slope) as f32
        })
        .collect()
}

/// Rough hash terrain: a cone plus noise of `amp` metres.
fn rough(n: usize, px: f64, amp: f32) -> Vec<f32> {
    let c = cone(n, px, 1.2);
    c.iter()
        .enumerate()
        .map(|(i, h)| h + amp * hash_unit(7, 1, (i % n) as i64, (i / n) as i64, 0))
        .collect()
}

fn on_device<T>(exec: &Arc<WgpuExecutor>, f: impl FnOnce(&mut dyn GpuCtx) -> T + Send) -> T
where
    T: Send,
{
    let mut f = Some(f);
    let mut res = None;
    let mut job = |gx: &mut dyn GpuCtx| {
        if let Some(f) = f.take() {
            res = Some(f(gx));
        }
        Ok(())
    };
    exec.run(256 << 20, &mut job).unwrap();
    res.unwrap()
}

fn cpu_cfg(c: &Cfg) -> talus::ThermalCfg {
    talus::ThermalCfg {
        talus: c.talus,
        cliff: c.cliff,
        rate: c.rate,
        weather: c.weather,
        mode: match c.mode {
            Mode::Talus => talus::Mode::Talus,
            Mode::Collapse => talus::Mode::Collapse,
        },
        erode_bedrock: c.erode_bedrock,
        anisotropy: c.anisotropy,
        direction: c.direction,
        removal_rate: c.removal_rate,
    }
}

fn never(_: u32) -> Result<(), terrane_core::error::NodeError> {
    Ok(())
}

// ---- tests ----------------------------------------------------------------------------------

/// Rule 12 through the testkit runner (all ten checks, tier from `TERRANE_TIER`).
#[test]
fn rule_12() {
    let report = check_gpu_kernels(
        terrane_pack_erosion::register,
        attach_thermal,
        Tier::from_env(),
    );
    println!("{}", report.summary());
    if let Some(why) = &report.skipped {
        println!("skipped: {why}");
        return;
    }
    report.assert_ok();
    let kr = report
        .kernels
        .iter()
        .find(|k| k.type_id == node::THERMAL_SPEC.type_id)
        .expect("thermal checked");
    for c in Check::ALL {
        assert!(kr.passed(c), "{c:?}:\n{}", kr.summary());
    }
}

/// The CPU kernel's `cone_relaxes_to_the_talus_angle_with_exact_mass`, on the GPU path.
#[test]
fn talus_cone_on_the_gpu() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let n = 41;
    let px = 10.0;
    let h = cone(n, px, 1.7); // about 60 degrees
    let (bed, deb) = k::layers_from_surface(&h, &vec![0.0; n * n]);
    let m0: i128 = bed.iter().chain(&deb).map(|v| i128::from(*v)).sum();
    let talus_tan = terrane_core::ops::fmath::tan64(terrane_core::ops::fmath::to_radians64(30.0));
    let cfg = Cfg::talus(talus_tan, 0.2);
    let win = Window {
        w: n as u32,
        h: n as u32,
        px,
        area: None,
        removal: None,
    };
    let (b, d) = on_device(&exec, |gx| {
        relax_layers(gx, &win, &cfg, &bed, &deb, 1500).unwrap()
    });
    let m1: i128 = b.iter().chain(&d).map(|v| i128::from(*v)).sum();
    assert_eq!(m1, m0, "mass must be exact");
    assert!(d.iter().all(|v| *v >= 0));
    let surf: Vec<i64> = b.iter().zip(&d).map(|(a, c)| a + c).collect();
    let mut ms = 0.0f64;
    for y in 0..n {
        for x in 0..n {
            for (dx, dy) in k::D8 {
                let (nx, ny) = (x as i64 + i64::from(dx), y as i64 + i64::from(dy));
                if nx < 0 || ny < 0 || nx >= n as i64 || ny >= n as i64 {
                    continue;
                }
                let len = if dx != 0 && dy != 0 {
                    std::f64::consts::SQRT_2
                } else {
                    1.0
                };
                let j = ny as usize * n + nx as usize;
                ms = ms.max((surf[y * n + x] - surf[j]) as f64 / k::Q / (px * len));
            }
        }
    }
    println!("max slope {ms:.4} (talus {talus_tan:.4})");
    assert!(ms <= talus_tan * 1.05, "max slope {ms} above the talus");
    assert!(ms >= talus_tan * 0.8, "max slope {ms} far below the talus");
    // and the CPU kernel ends within the tolerance
    let cpu = talus::run(
        talus::Grid { w: n, h: n, px },
        &cpu_cfg(&cfg),
        None,
        None,
        talus::Layers::from_surface(&h, &vec![0.0; n * n]),
        1500,
        never,
    )
    .unwrap();
    let worst = (0..n * n)
        .map(|i| (cpu.layers.surface(i) - surf[i]).unsigned_abs())
        .max()
        .unwrap();
    println!(
        "largest difference to the CPU: {:.3e} m",
        worst as f64 / k::Q
    );
    assert!((worst as f64 / k::Q) < 1e-3 * f64::from(span()));
}

/// The integer kernel on the GPU against `talus::run` on a rough 97 x 83 field for one
/// configuration: the metres readout is the integer state, the mass is exact (or the removed
/// mass matches the CPU's), the surface is within tolerance and the debris stays non-negative.
fn check_layers_against_cpu(
    exec: &Arc<WgpuExecutor>,
    label: &str,
    cfg: Cfg,
    with_area: bool,
    with_removal: bool,
) {
    let (w, h, px) = (97usize, 83usize, 4.0);
    let n = w * h;
    let hs: Vec<f32> = rough(w.max(h), px, 6.0)
        .chunks(w.max(h))
        .take(h)
        .flat_map(|r| r[..w].to_vec())
        .collect();
    let deb0: Vec<f32> = (0..n)
        .map(|i| 2.0 * hash_unit(9, 2, (i % w) as i64, (i / w) as i64, 0))
        .collect();
    let area: Vec<f32> = (0..n)
        .map(|i| hash_unit(3, 3, (i % w) as i64, (i / w) as i64, 0))
        .collect();
    let removal: Vec<f32> = (0..n).map(|i| if i % w < 20 { 1.0 } else { 0.0 }).collect();
    let win = Window {
        w: w as u32,
        h: h as u32,
        px,
        area: with_area.then_some(&area[..]),
        removal: with_removal.then_some(&removal[..]),
    };
    let (bed, deb) = k::layers_from_surface(&hs, &deb0);
    let m0: i128 = bed.iter().chain(&deb).map(|v| i128::from(*v)).sum();
    let steps = 60;
    let (gb, gd) = on_device(exec, |gx| {
        relax_layers(gx, &win, &cfg, &bed, &deb, steps).unwrap()
    });
    let (dh, dm) = on_device(exec, |gx| relax(gx, &win, &cfg, &bed, &deb, steps).unwrap());
    let cpu = talus::run(
        talus::Grid { w, h, px },
        &cpu_cfg(&cfg),
        win.area,
        win.removal,
        talus::Layers::from_surface(&hs, &deb0),
        steps,
        never,
    )
    .unwrap();
    // the metres readout is the integer state
    for i in 0..n {
        let s0 = bed[i] + deb[i];
        assert_eq!(
            dh[i],
            ((gb[i] + gd[i] - s0) as f64 / k::Q) as f32,
            "{label} {i}"
        );
        assert_eq!(dm[i], (gd[i] as f64 / k::Q) as f32, "{label} {i}");
    }
    let m1: i128 = gb.iter().chain(&gd).map(|v| i128::from(*v)).sum();
    let mc = cpu.layers.total();
    if with_removal {
        // mass changes by the removed debris: the GPU's change within 1e-5 of the CPU's
        let (cg, cc) = ((m0 - m1) as f64, (m0 - mc) as f64);
        println!("{label}: removed {:.3e} quanta (CPU {cc:.3e})", cg);
        assert!(cc > 0.0);
        assert!(
            ((cg - cc) / cc).abs() < 1e-5,
            "{label}: removed {cg} vs {cc}"
        );
    } else {
        assert_eq!(m1, m0, "{label}: GPU mass must be exact");
        assert_eq!(mc, m0);
    }
    let cs: Vec<f32> = (0..n)
        .map(|i| (cpu.layers.surface(i) as f64 / k::Q) as f32)
        .collect();
    let gs: Vec<f32> = (0..n)
        .map(|i| ((gb[i] + gd[i]) as f64 / k::Q) as f32)
        .collect();
    let rep = THERMAL_TOL.compare(&cs, &gs, span());
    let moved = (0..n)
        .filter(|i| cpu.layers.surface(*i) != bed[*i] + deb[*i])
        .count();
    let equal = (0..n)
        .filter(|i| cpu.layers.surface(*i) == gb[*i] + gd[*i])
        .count();
    println!(
        "{label}: max {:.3e} m, rms {:.3e} m, {} outliers; {moved} cells moved, {equal} of {n} equal to the quantum",
        rep.max_abs, rep.rms, rep.outliers
    );
    assert!(moved > n / 10, "{label}: too little moved for a test");
    assert!(rep.pass, "{label}");
    assert!(gd.iter().all(|d| *d >= 0));
}

fn tan_deg(deg: f64) -> f64 {
    terrane_core::ops::fmath::tan64(terrane_core::ops::fmath::to_radians64(deg))
}

#[test]
fn talus_layers_match_the_cpu_kernel() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    check_layers_against_cpu(
        &exec,
        "talus",
        Cfg::talus(tan_deg(30.0), 0.15),
        false,
        false,
    );
}

#[test]
fn collapse_with_anisotropy_layers_match_the_cpu_kernel() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let cfg = Cfg {
        mode: Mode::Collapse,
        anisotropy: 0.9,
        direction: [0.6, 0.8],
        ..Cfg::talus(tan_deg(25.0), 0.2)
    };
    check_layers_against_cpu(&exec, "collapse + anisotropy", cfg, false, false);
}

#[test]
fn layers_without_bedrock_erosion_match_the_cpu_kernel() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let cfg = Cfg {
        erode_bedrock: false,
        ..Cfg::talus(tan_deg(20.0), 0.2)
    };
    check_layers_against_cpu(&exec, "no bedrock", cfg, false, false);
}

#[test]
fn layers_with_an_area_mask_match_the_cpu_kernel() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let cfg = Cfg::talus(tan_deg(28.0), 0.1);
    check_layers_against_cpu(&exec, "area mask", cfg, true, false);
}

#[test]
fn layers_with_a_removal_mask_match_the_cpu_kernel() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let cfg = Cfg {
        removal_rate: 0.5,
        weather: 0.8,
        ..Cfg::talus(tan_deg(30.0), 0.15)
    };
    check_layers_against_cpu(&exec, "removal mask", cfg, false, true);
}

#[test]
fn a_window_taller_than_32_bit_words_is_unsupported() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let tall: Vec<f32> = (0..16)
        .map(|i| if i == 0 { 20_000.0 } else { 0.0 })
        .collect();
    let (b, d) = k::layers_from_surface(&tall, &[0.0; 16]);
    let win = Window {
        w: 4,
        h: 4,
        px: 1.0,
        area: None,
        removal: None,
    };
    let e = on_device(&exec, |gx| {
        relax(gx, &win, &Cfg::talus(0.5, 0.1), &b, &d, 1).err()
    });
    assert_eq!(e, Some(terrane_core::gpu::types::GpuError::Unsupported));
}

/// The node through the engine, CPU against strict GPU, at 4x and 16x above S.
#[test]
fn node_matches_the_cpu() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    // grid 512 (32 m); S 128 (4x) and S 32 (16x)
    let r = Region::on_grid(32.0, 101, 37, 160, 144);
    let mut worst: BTreeMap<&str, (f32, f32, u64)> = BTreeMap::new();
    for ctx in [128u32, 32] {
        for (label, p, inp) in param_sets() {
            let t = Instant::now();
            let (cpu, gpu) = both(&exec, &p, inp, r, ctx);
            let label = format!("S {ctx}, {label}");
            assert_eq!(
                cpu.keys().collect::<Vec<_>>(),
                gpu.keys().collect::<Vec<_>>()
            );
            for (port, c) in &cpu {
                let d = compare(&label, port, c, &gpu[port]);
                let e = worst.entry(port).or_insert((0.0, 0.0, 0));
                *e = (e.0.max(d.max), e.1.max(d.rms), e.2.max(d.outliers));
            }
            // mass: the height sums agree within 1e-5 relative
            let (sc, sg) = (sum(&cpu["height"]), sum(&gpu["height"]));
            let rel = (sg - sc).abs() / sc.abs().max(1.0);
            println!(
                "{label}: mass {sc:.6e} vs {sg:.6e}, relative {rel:.2e} ({:.0} ms)",
                t.elapsed().as_secs_f64() * 1e3
            );
            assert!(rel < 1e-5, "{label}: mass {rel}");
            // the detail steps changed something
            assert!(
                cpu["height"].data() != gpu["height"].data()
                    || cpu["wear"].data().iter().any(|w| *w > 0.0),
                "{label}: nothing to compare"
            );
        }
    }
    println!("worst per output (max, rms, outliers): {worst:?}");
}

/// Rule 3b on the GPU path: context = request / 4 (one refine level), halo cap 32, 3 x 3 tiles
/// at odd offsets against the GPU whole at the same context, and against the CPU.
#[test]
fn coarse_path_one_refine_level() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let grid = 512u32;
    let world = WorldInfo::default();
    let px = world.px_for_res(grid);
    let whole = Region::on_grid(px, 129, 87, 192, 192);
    let o = EvalOpts {
        halo_cap_px: 32,
        ..opts(grid / 4)
    };
    for detail in [1i64, 4] {
        let p = thermal_params()
            .with("iterations", ParamValue::Int(40))
            .with("talus", ParamValue::Angle(20.0))
            .with("talus_detail", ParamValue::Int(detail));
        let (g, id) = graph(&p, Inputs::default());
        let (fx, go) = gpu_opts(&exec, o.clone());
        let px_e = engine();
        let w = eval(&px_e, &g, id, whole, &go);
        assert!(fx.records().iter().any(|j| j.did_gpu_work()));
        let cpu = eval(&engine(), &g, id, whole, &o);
        let cuts = [0u32, 61, 129, 192];
        let mut tiled: BTreeMap<&str, Field> = w
            .iter()
            .map(|(p, f)| (*p, Field::new(f.kind, whole)))
            .collect();
        for ty in 0..3 {
            for tx in 0..3 {
                let t = Region::on_grid(
                    px,
                    129 + i64::from(cuts[tx]),
                    87 + i64::from(cuts[ty]),
                    cuts[tx + 1] - cuts[tx],
                    cuts[ty + 1] - cuts[ty],
                );
                let part = eval(&px_e, &g, id, t, &go);
                for (p, f) in &part {
                    tiled.get_mut(p).unwrap().paste(f).unwrap();
                }
            }
        }
        for (p, a) in &w {
            let b = &tiled[p];
            let (lo, hi) = a
                .data()
                .iter()
                .fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
            let range = (hi - lo).max(1e-6);
            let worst = a
                .data()
                .iter()
                .zip(b.data())
                .map(|(x, y)| (x - y).abs())
                .fold(0.0f32, f32::max);
            println!(
                "detail {detail} `{p}`: tiles against whole {:.2e} of the range",
                worst / range
            );
            assert!(worst <= 1e-5 * range, "detail {detail} `{p}`: tiles differ");
            compare(&format!("3b detail {detail}"), p, &cpu[p], a);
        }
    }
}

/// A long run stops at the next checkpoint after a cancel.
#[test]
fn cancel_between_batches() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let n = 384usize;
    let hs = rough(n, 2.0, 4.0);
    let (bed, deb) = k::layers_from_surface(&hs, &vec![0.0; n * n]);
    let win = Window {
        w: n as u32,
        h: n as u32,
        px: 2.0,
        area: None,
        removal: None,
    };
    let cfg = Cfg::talus(0.6, 0.15);
    // warm up (pipelines compiled)
    on_device(&exec, |gx| relax(gx, &win, &cfg, &bed, &deb, 1).unwrap());
    let cancel = Arc::new(AtomicCancel::<std::sync::atomic::AtomicBool>::new());
    let c2 = cancel.clone();
    let t0 = Instant::now();
    let h = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        c2.cancel();
        Instant::now()
    });
    let mut job = |gx: &mut dyn GpuCtx| relax(gx, &win, &cfg, &bed, &deb, 5000).map(|_| ());
    let res = exec.run_cancellable(256 << 20, cancel.as_ref(), &mut job);
    let done = Instant::now();
    let at = h.join().unwrap();
    let latency = done.saturating_duration_since(at);
    println!(
        "cancelled after {:.0} ms, returned {:.1} ms after the cancel",
        (at - t0).as_secs_f64() * 1e3,
        latency.as_secs_f64() * 1e3
    );
    assert_eq!(res, Err(terrane_core::gpu::types::GpuError::Cancelled));
    assert!(latency < Duration::from_secs(1), "latency {latency:?}");
    // the device is usable afterwards
    let (dh, _) = on_device(&exec, |gx| relax(gx, &win, &cfg, &bed, &deb, 2).unwrap());
    assert_eq!(dh.len(), n * n);
}

/// By hand: lavapipe against the CPU tile phase (estimates for the module docs). Each side
/// first evaluates one region (prepare and pipelines warm), then the timed run is a second
/// region of the same size: the tile phase and the fixture inputs only.
#[test]
#[ignore]
fn speed_table() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let world = WorldInfo::default();
    let px = world.px_for_res(4096);
    let warm = Region::on_grid(px, 512, 1024, 1024, 1024);
    let timed = Region::on_grid(px, 1536, 2048, 1024, 1024);
    let n = timed.pixel_count() as f64;
    for detail in [4i64, 16] {
        let p = thermal_params()
            .with("iterations", ParamValue::Int(20))
            .with("talus", ParamValue::Angle(8.0))
            .with("talus_detail", ParamValue::Int(detail));
        let (g, id) = graph(&p, Inputs::default());
        let o = opts(256);
        let e = engine();
        let _ = eval_one(&e, &g, id, warm, &o);
        let t = Instant::now();
        let c = eval_one(&e, &g, id, timed, &o);
        let cpu = t.elapsed().as_secs_f64();
        let (_fx, go) = gpu_opts(&exec, o.clone());
        let e = engine();
        let _ = eval_one(&e, &g, id, warm, &go);
        let t = Instant::now();
        let gf = eval_one(&e, &g, id, timed, &go);
        let gpu = t.elapsed().as_secs_f64();
        let rep = THERMAL_TOL.compare(c.data(), gf.data(), span());
        println!(
            "detail {detail}: CPU {:.0} ns/px ({} threads), lavapipe {:.0} ns/px; max {:.2e} of the span",
            cpu * 1e9 / n,
            runner::eval_threads().unwrap_or(0),
            gpu * 1e9 / n,
            rep.max_abs / span()
        );
    }
}

fn eval_one(
    px: &ParallelExecutor,
    g: &GraphSnapshot,
    id: NodeId,
    r: Region,
    o: &EvalOpts,
) -> Arc<Field> {
    let out = px.evaluate(g, &PortRef::new(id, "height"), r, o, &CancelToken::new());
    out.result.unwrap().as_field().cloned().unwrap()
}

#[test]
fn tolerance_is_the_plan_target() {
    assert_eq!(
        THERMAL_TOL,
        GpuTol {
            max_abs: 1e-3,
            rms: 1e-4,
            outlier_fraction: 1e-4
        }
    );
}

/// GP2's self-test probe (the check that runs on the user's GPU) passes for the kernel and
/// really runs the shader (the probe's `prepare` is a refine level below the probe).
#[test]
fn self_test_probe_runs_the_shader() {
    use terrane_gpu::selftest::{Outcome, PROBE_SIDE, probe};
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let fx = Arc::new(FaultyExecutor::new(exec.clone()));
    let dynx: Arc<dyn GpuExecutor> = fx.clone();
    let r = probe(&dynx, &node::ThermalErosion, &THERMAL_KERNEL, PROBE_SIDE);
    println!(
        "{:?}: {} (max {:.2e})",
        r.outcome, r.record.detail, r.record.max_abs
    );
    assert_eq!(r.outcome, Outcome::Passed, "{}", r.record.detail);
    let recs = fx.records();
    assert!(!recs.is_empty() && recs.iter().all(|j| j.did_gpu_work()));
}
