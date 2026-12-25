//! GP7: the GPU kernel of the tile phase of `aeolian.wind_sand` against the CPU reference
//! (pack aeolian, N13), on the shared test device (lavapipe here). Run (one process, one
//! device):
//!
//! `tools/agent-env.sh GP7 gpu -- cargo test -p terrane-gpu-kernels --test sand_parity -- --test-threads=1`
//!
//! - `rule_12`: every check of rule 12 (terrane-testkit-gpu), tier from `TERRANE_TIER`;
//! - `node_matches_the_cpu`: the node through the engine, CPU against strict GPU, at S, 4x and
//!   16x above S, with and without ripples, every output, the volume report and the sand sum;
//! - `far_from_the_origin`: ripples and slip faces far from the world origin (the lattice and
//!   phase tables keep world coordinates out of the GPU's floats).
//!
//! The avalanche steps share the snow kernel's relaxation, tested in `snow_parity.rs`.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;
use terrane_core::data::PortKind;
use terrane_core::eval::backend::BackendTag;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::cost::StaticCost;
use terrane_core::gpu::registry::GpuRegistry;
use terrane_core::gpu::types::{ComputePolicy, GpuSetup, SelfTest};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_gpu::executor::WgpuExecutor;
use terrane_gpu_kernels::sand::{SAND_KERNEL, SAND_TOL};
use terrane_pack_aeolian::sand as node;
use terrane_testkit::cfg::Tier;
use terrane_testkit::fixtures::{self, MaskShape, Terrain, source_type};
use terrane_testkit_gpu::faulty::FaultyExecutor;
use terrane_testkit_gpu::parity::{Check, check_gpu_kernels};
use terrane_testkit_gpu::runner;

// ---- harness --------------------------------------------------------------------------------

fn attach_sand(r: &mut GpuRegistry) {
    r.attach(&SAND_KERNEL);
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

/// Wind Sand with `p` on a ridged fixture terrain, with an optional collect mask.
fn graph(p: &Params, collect: bool) -> (GraphSnapshot, NodeId) {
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
    if collect {
        wire(PortKind::Mask, MaskShape::Pattern.variant(), 3, "collect");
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
    attach_sand(&mut kr);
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
            if *n == id && *key == "sand_volume_m3" {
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
    let rep = SAND_TOL.compare(cpu.data(), gpu.data(), scale);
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

// ---- tests ----------------------------------------------------------------------------------

/// Rule 12 through the testkit runner (all checks, tier from `TERRANE_TIER`).
#[test]
fn rule_12() {
    let report = check_gpu_kernels(
        terrane_pack_aeolian::register,
        attach_sand,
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

/// The node through the engine, CPU against strict GPU, at S, 4x and 8x above S.
#[test]
fn node_matches_the_cpu() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let world = WorldInfo::default();
    let base = Params::defaults(node::SPEC.params).with("iterations", ParamValue::Int(30));
    let sets = [
        ("defaults", base.clone(), false),
        (
            "north-east wind, collect mask, large ripples",
            base.clone()
                .with("wind_from", ParamValue::Angle(40.0))
                .with("ripple_height", ParamValue::Float(1.5))
                .with("ripple_spacing", ParamValue::Float(60.0)),
            true,
        ),
        (
            "no ripples",
            base.with("ripple_height", ParamValue::Float(0.0)),
            false,
        ),
    ];
    // (grid of the request, S): at S (copy on the host), 4x and 16x above S
    for (grid, ctx) in [(512u32, 512u32), (2048, 512), (2048, 256)] {
        let px = world.px_for_res(grid);
        let r = Region::on_grid(
            px,
            i64::from(grid / 4) + 1,
            i64::from(grid / 4) - 3,
            160,
            144,
        );
        for (label, p, collect) in &sets {
            let t = Instant::now();
            let (g, id) = graph(p, *collect);
            let (cpu, vc) = eval(&engine(), &g, id, r, &opts(ctx));
            let (fx, o) = gpu_opts(&exec, opts(ctx));
            let (gpu, vg) = eval(&engine(), &g, id, r, &o);
            assert!(fx.records().iter().any(|j| j.did_gpu_work()));
            let label = format!("grid {grid}, S {ctx}, {label}");
            for (port, c) in &cpu {
                compare(&label, port, c, &gpu[port]);
            }
            for port in ["bedrock", "shadow"] {
                assert_eq!(cpu[port].data(), gpu[port].data(), "{label} `{port}`");
            }
            let (sc, sg) = (sum(&cpu["sand_depth"]), sum(&gpu["sand_depth"]));
            let rel = (sg - sc).abs() / sc.abs().max(1.0);
            let slip = gpu["slip_face"].data().iter().filter(|v| **v > 0.5).count();
            println!(
                "{label}: volume report {vc:.6e} vs {vg:.6e}; sand sum {sc:.6e} vs {sg:.6e}, relative {rel:.2e}; {slip} slip face px ({:.1} s)",
                t.elapsed().as_secs_f64()
            );
            assert!(sc > 0.0, "{label}: no sand to compare");
            assert_eq!(vc.to_bits(), vg.to_bits(), "{label}: volume report");
            assert!(rel < 1e-4, "{label}: sand sum {rel}");
        }
    }
}

/// Ripples and slip faces far from the world origin, in a large world: the host tables keep
/// world coordinates out of the GPU's floats, so the far corner matches the CPU like the centre.
#[test]
fn far_from_the_origin() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let world = WorldInfo {
        rect: terrane_core::region::DRect::new(glam::DVec2::ZERO, glam::DVec2::splat(262_144.0)),
        ..WorldInfo::default()
    };
    let p = Params::defaults(node::SPEC.params)
        .with("iterations", ParamValue::Int(10))
        .with("ripple_spacing", ParamValue::Float(12.0));
    let (g, id) = graph(&p, false);
    // 1 m pixels in the far corner; S 512 (512 m pixels)
    let r = Region::on_grid(1.0, 262_144 - 300, 262_144 - 260, 128, 96);
    let o = EvalOpts {
        world: world.clone(),
        ..opts(512)
    };
    let (cpu, _) = eval(&engine(), &g, id, r, &o);
    let (fx, go) = gpu_opts(&exec, o);
    let (gpu, _) = eval(&engine(), &g, id, r, &go);
    assert!(fx.records().iter().any(|j| j.did_gpu_work()));
    for (port, c) in &cpu {
        compare("far corner", port, c, &gpu[port]);
    }
}
