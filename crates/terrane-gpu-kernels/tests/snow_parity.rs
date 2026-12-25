//! GP7: the GPU kernel of the tile phase of `aeolian.snow_cover` against the CPU reference
//! (pack aeolian, N13), on the shared test device (lavapipe here). Run (one process, one
//! device):
//!
//! `tools/agent-env.sh GP7 gpu -- cargo test -p terrane-gpu-kernels --test snow_parity -- --test-threads=1`
//!
//! - `rule_12`: every check of rule 12 (terrane-testkit-gpu), tier from `TERRANE_TIER`;
//! - `relaxation_matches_the_cpu`: the B-spline copy and both relaxation rules on the GPU
//!   against the pack's functions, with the volume kept;
//! - `node_matches_the_cpu`: the node through the engine, CPU against strict GPU, 4x and 16x
//!   above S, every output, the volume report and the snow sum;
//! - `cancel_between_batches`: a long run stops at the next checkpoint.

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
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::cost::StaticCost;
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{ComputePolicy, GpuCtx, GpuError, GpuExecutor, GpuSetup, SelfTest};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::ops::hash::hash_unit;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_gpu::executor::WgpuExecutor;
use terrane_gpu_kernels::snow::{Rule, SNOW_KERNEL, SNOW_TOL, SOFT_RATE, TALUS_RATE, relax_consts};
use terrane_pack_aeolian::relax as cpu;
use terrane_pack_aeolian::snow as node;
use terrane_testkit::cfg::Tier;
use terrane_testkit::fixtures::{self, MaskShape, Terrain, source_type};
use terrane_testkit_gpu::faulty::FaultyExecutor;
use terrane_testkit_gpu::parity::{Check, check_gpu_kernels};
use terrane_testkit_gpu::runner;

// ---- harness --------------------------------------------------------------------------------

fn attach_snow(r: &mut GpuRegistry) {
    r.attach(&SNOW_KERNEL);
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    fixtures::register(&mut r);
    terrane_pack_aeolian::register(&mut r);
    Arc::new(r)
}

fn engine() -> ParallelExecutor {
    ParallelExecutor::new(Arc::new(Engine::new(registry(), Budget::new(4 << 30))))
}

fn span() -> f32 {
    WorldInfo::default().height_span()
}

/// Snow Cover with `p` on a ridged fixture terrain, with an optional snowfall mask.
fn graph(p: &Params, snowfall: bool) -> (GraphSnapshot, NodeId) {
    let mut g = GraphDoc::new();
    let mut t = NodeDoc::new(node::SPEC.type_id);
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
    if snowfall {
        wire(PortKind::Mask, MaskShape::Pattern.variant(), 3, "snowfall");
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
    attach_snow(&mut kr);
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

type Outs = BTreeMap<String, Arc<Field>>;

/// Every output of the node on `r` (mask set maps as `masks/<key>`), and the volume report.
fn eval(
    px: &ParallelExecutor,
    g: &GraphSnapshot,
    id: NodeId,
    r: Region,
    o: &EvalOpts,
) -> (Outs, f64) {
    let mut m = Outs::new();
    let mut volume = f64::NAN;
    for o_spec in node::SPEC.outputs {
        let p = o_spec.id;
        let out = px.evaluate(g, &PortRef::new(id, p), r, o, &CancelToken::new());
        assert!(out.report.gpu_notices.is_empty(), "{p}: notice");
        if o.compute.is_some() {
            let tags = out.exec.backends.get(&id).cloned().unwrap_or_default();
            assert!(
                tags.iter().any(BackendTag::is_gpu),
                "{p}: not on the GPU: {tags:?}"
            );
        }
        for (n, key, v) in &out.report.stats {
            if *n == id && *key == "snow_volume_m3" {
                volume = *v;
            }
        }
        let d = out.result.unwrap();
        match d.as_field() {
            Some(f) => {
                m.insert(p.to_string(), f.clone());
            }
            None => {
                for (k, f) in &d.as_masks().unwrap().maps {
                    m.insert(format!("masks/{k}"), f.clone());
                }
            }
        }
    }
    (m, volume)
}

fn compare(label: &str, port: &str, cpu: &Field, gpu: &Field) {
    assert_eq!(cpu.region, gpu.region, "{label} {port}");
    assert!(gpu.all_finite(), "{label} {port}: not finite");
    let scale = match cpu.kind {
        FieldKind::Height => span(),
        _ => 1.0,
    };
    let rep = SNOW_TOL.compare(cpu.data(), gpu.data(), scale);
    println!(
        "{label} `{port}`: max {:.2e}, rms {:.2e} of the scale, {} outliers of {}",
        rep.max_abs / scale,
        rep.rms / scale,
        rep.outliers,
        rep.values
    );
    assert!(rep.pass, "{label} `{port}`: outside the tolerance");
}

fn sum(f: &Field) -> f64 {
    f.data().iter().map(|v| f64::from(*v)).sum()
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

// ---- tests ----------------------------------------------------------------------------------

/// Rule 12 through the testkit runner (all checks, tier from `TERRANE_TIER`).
#[test]
fn rule_12() {
    let report = check_gpu_kernels(
        terrane_pack_aeolian::register,
        attach_snow,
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
        .find(|k| k.type_id == node::SPEC.type_id)
        .expect("kernel checked");
    for c in Check::ALL {
        assert!(kr.passed(c), "{c:?}:\n{}", kr.summary());
    }
}

/// The B-spline copy and both relaxation rules on the GPU against the pack's functions.
#[test]
fn relaxation_matches_the_cpu() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let src_r = Region::on_grid(16.0, 11, -7, 30, 26);
    let src = Field::from_fn(FieldKind::Height, src_r, |x, y, _| {
        (4.0 * hash_unit(5, 1, i64::from(x), i64::from(y), 0) - 1.0).max(0.0)
    });
    let w = Region::on_grid(4.0, 47, -25, 101, 89);
    let n = w.pixel_count() as usize;
    let bed: Vec<f32> = (0..n)
        .map(|i| {
            let (x, y) = ((i % 101) as f32, (i / 101) as f32);
            3.0 * x + 0.5 * y + 4.0 * hash_unit(6, 2, x as i64, y as i64, 0)
        })
        .collect();
    let cpu_copy: Vec<f32> = terrane_pack_aeolian::common::onto_smooth(&src, w)
        .data()
        .iter()
        .map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 })
        .collect();
    let rules = [
        (
            Rule::Talus {
                tan: 0.6,
                rate: TALUS_RATE,
            },
            cpu::Rule::Talus {
                tan: 0.6,
                rate: TALUS_RATE,
            },
        ),
        (
            Rule::Diffuse {
                rate: SOFT_RATE,
                tan: 0.9,
            },
            cpu::Rule::Diffuse {
                rate: SOFT_RATE,
                tan: 0.9,
            },
        ),
    ];
    for (gr, cr) in rules {
        let steps = 12;
        let gpu = on_device(&exec, |gx| {
            terrane_gpu_kernels::snow::relax_on_gpu(gx, &src, w, &bed, gr, steps).unwrap()
        });
        let mut c = cpu_copy.clone();
        cpu::relax(cpu::Grid::of(&w), &bed, &mut c, cr, steps, || Ok(())).unwrap();
        let rep = SNOW_TOL.compare(&c, &gpu, span());
        let (sc, sg): (f64, f64) = (
            c.iter().map(|v| f64::from(*v)).sum(),
            gpu.iter().map(|v| f64::from(*v)).sum(),
        );
        let moved = c.iter().zip(&cpu_copy).filter(|(a, b)| a != b).count();
        println!(
            "{gr:?}: max {:.3e} m, rms {:.3e} m; {moved} of {n} moved; volume {sc:.6e} vs {sg:.6e}",
            rep.max_abs, rep.rms
        );
        assert!(moved > n / 4, "too little moved for a test");
        assert!(rep.pass && rep.max_abs < 1e-3, "{gr:?}");
        assert!((sg - sc).abs() <= 1e-5 * sc, "{gr:?}: volume");
        assert!(gpu.iter().all(|v| *v >= 0.0));
    }
    // relax_consts layout: lengths, rate, tan, rule
    assert_eq!(relax_consts(1.0, rules[0].0).len(), 11);
}

/// The node through the engine, CPU against strict GPU, at 4x and 16x above S.
#[test]
fn node_matches_the_cpu() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let world = WorldInfo::default();
    let px = world.px_for_res(2048);
    let r = Region::on_grid(px, 801, 537, 160, 144);
    let base = Params::defaults(node::SPEC.params)
        .with("snow_line", ParamValue::Float(0.0))
        .with("iterations", ParamValue::Int(20));
    let sets = [
        ("defaults", base.clone(), false),
        (
            "12 detail steps, snowfall mask, steep limit",
            base.clone()
                .with("detail", ParamValue::Int(12))
                .with("slope_limit", ParamValue::Angle(30.0)),
            true,
        ),
        ("no detail", base.with("detail", ParamValue::Int(0)), false),
    ];
    for ctx in [512u32, 128] {
        for (label, p, snowfall) in &sets {
            let t = Instant::now();
            let (g, id) = graph(p, *snowfall);
            let (cpu, vc) = eval(&engine(), &g, id, r, &opts(ctx));
            let (fx, o) = gpu_opts(&exec, opts(ctx));
            let (gpu, vg) = eval(&engine(), &g, id, r, &o);
            assert!(fx.records().iter().any(|j| j.did_gpu_work()));
            let label = format!("S {ctx}, {label}");
            for (port, c) in &cpu {
                compare(&label, port, c, &gpu[port]);
            }
            for port in ["melt_water", "avalanche_deposit"] {
                assert_eq!(cpu[port].data(), gpu[port].data(), "{label} `{port}`");
            }
            let (sc, sg) = (sum(&cpu["snow_depth"]), sum(&gpu["snow_depth"]));
            let rel = (sg - sc).abs() / sc.abs().max(1.0);
            println!(
                "{label}: volume report {vc:.6e} vs {vg:.6e}; snow sum {sc:.6e} vs {sg:.6e}, relative {rel:.2e} ({:.1} s)",
                t.elapsed().as_secs_f64()
            );
            assert!(sc > 0.0, "{label}: no snow to compare");
            assert_eq!(vc.to_bits(), vg.to_bits(), "{label}: volume report");
            assert!(rel < 1e-4, "{label}: snow sum {rel}");
        }
    }
}

/// A long run stops at the next checkpoint after a cancel.
#[test]
fn cancel_between_batches() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let src = Field::from_fn(
        FieldKind::Height,
        Region::on_grid(8.0, 0, 0, 100, 100),
        |x, _, _| x as f32 * 0.1,
    );
    let w = Region::on_grid(2.0, 0, 0, 384, 384);
    let bed: Vec<f32> = (0..384 * 384).map(|i| (i % 384) as f32).collect();
    let rule = Rule::Talus {
        tan: 0.5,
        rate: TALUS_RATE,
    };
    on_device(&exec, |gx| {
        terrane_gpu_kernels::snow::relax_on_gpu(gx, &src, w, &bed, rule, 1).unwrap()
    });
    let cancel = Arc::new(AtomicCancel::<std::sync::atomic::AtomicBool>::new());
    let c2 = cancel.clone();
    let h = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        c2.cancel();
        Instant::now()
    });
    let mut job = |gx: &mut dyn GpuCtx| {
        terrane_gpu_kernels::snow::relax_on_gpu(gx, &src, w, &bed, rule, 5000).map(|_| ())
    };
    let res = exec.run_cancellable(256 << 20, cancel.as_ref(), &mut job);
    let done = Instant::now();
    let at = h.join().unwrap();
    let latency = done.saturating_duration_since(at);
    println!(
        "returned {:.1} ms after the cancel",
        latency.as_secs_f64() * 1e3
    );
    assert_eq!(res, Err(GpuError::Cancelled));
    assert!(latency < Duration::from_secs(1), "{latency:?}");
}
