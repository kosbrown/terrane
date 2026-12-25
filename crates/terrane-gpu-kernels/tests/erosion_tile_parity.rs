//! GP7: the GPU kernels of the tile phase of `erosion.hydraulic_erosion` and
//! `erosion.cut_deepen` against the CPU reference (pack erosion, N11, HR9, HL4, HL23), on the
//! shared test device (lavapipe here). Run (one process, one device):
//!
//! `tools/agent-env.sh GP7 gpu -- cargo test -p terrane-gpu-kernels --test erosion_tile_parity -- --test-threads=1`
//!
//! - `rule_12`: every check of rule 12 (terrane-testkit-gpu) for both kernels, tier from
//!   `TERRANE_TIER`;
//! - `loops_match_the_cpu`: the incision and relaxation loops on the GPU against the pack's CPU
//!   functions (with and without a floor);
//! - `node_matches_the_cpu`: the nodes through the engine, CPU against strict GPU, 4x above S,
//!   every output: the drainage outputs bit-equal, the stream overlap of rule 4 on the GPU path,
//!   the volume report and the height sum;
//! - `cancel_between_batches`: a long loop stops at the next checkpoint.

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
use terrane_core::gpu::types::{ComputePolicy, GpuCtx, GpuError, GpuExecutor, GpuSetup, SelfTest};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::STREAM_OVERLAP_DILATE;
use terrane_core::node::offload::{JacobiJob, TileOffload};
use terrane_core::ops::hash::hash_unit;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_gpu::executor::WgpuExecutor;
use terrane_gpu_kernels::erosion_tile::{
    CUT_KERNEL, GpuOffload, HYDRO_KERNEL, INCISE_LOOP, RELAX_LOOP, TILE_TOL,
};
use terrane_pack_erosion::common::{RELAX_RATE, clamp_to_floor, relax_consts, relax_with_floor};
use terrane_pack_erosion::hydraulic as node;
use terrane_pack_erosion::incise::{incise, incise_consts};
use terrane_pack_erosion::talus::Grid;
use terrane_testkit::cfg::Tier;
use terrane_testkit::fixtures::{self, MaskShape, Terrain, source_type};
use terrane_testkit::metrics::stream_overlap;
use terrane_testkit_gpu::faulty::FaultyExecutor;
use terrane_testkit_gpu::parity::{Check, check_gpu_kernels};
use terrane_testkit_gpu::runner;

// ---- harness --------------------------------------------------------------------------------

fn attach_both(r: &mut GpuRegistry) {
    r.attach(&HYDRO_KERNEL);
    r.attach(&CUT_KERNEL);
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

/// Optional inputs of a test graph.
#[derive(Clone, Copy, Default)]
struct Inputs {
    hardness: bool,
    area: bool,
}

/// The node `type_id` with `p` on a ridged fixture terrain.
fn graph(type_id: &str, p: &Params, inp: Inputs) -> (GraphSnapshot, NodeId) {
    let mut g = GraphDoc::new();
    let mut t = NodeDoc::new(type_id);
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
    if inp.hardness {
        wire(PortKind::Mask, MaskShape::Pattern.variant(), 3, "hardness");
    }
    if inp.area {
        wire(PortKind::Mask, MaskShape::Disc.variant(), 4, "area");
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
    attach_both(&mut kr);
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

fn outputs_of(type_id: &str) -> Vec<&'static str> {
    let spec = if type_id == node::HYDRO_SPEC.type_id {
        &node::HYDRO_SPEC
    } else {
        &node::CUT_SPEC
    };
    spec.outputs.iter().map(|o| o.id).collect()
}

fn eval(
    px: &ParallelExecutor,
    g: &GraphSnapshot,
    id: NodeId,
    type_id: &str,
    r: Region,
    o: &EvalOpts,
) -> Outs {
    let mut m = Outs::new();
    for p in outputs_of(type_id) {
        let out = px.evaluate(g, &PortRef::new(id, p), r, o, &CancelToken::new());
        assert!(out.report.gpu_notices.is_empty(), "{p}: notice");
        if o.compute.is_some() {
            let tags = out.exec.backends.get(&id).cloned().unwrap_or_default();
            assert!(
                tags.iter().any(BackendTag::is_gpu),
                "{p}: not on the GPU: {tags:?}"
            );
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
    m
}

/// CPU and strict GPU outputs of the node; asserts that the GPU ran loops.
fn both(
    exec: &Arc<WgpuExecutor>,
    type_id: &str,
    p: &Params,
    inp: Inputs,
    r: Region,
    ctx: u32,
) -> (Outs, Outs) {
    let (g, id) = graph(type_id, p, inp);
    let cpu = eval(&engine(), &g, id, type_id, r, &opts(ctx));
    let (fx, o) = gpu_opts(exec, opts(ctx));
    let gpu = eval(&engine(), &g, id, type_id, r, &o);
    let recs = fx.records();
    assert!(!recs.is_empty());
    assert!(recs.iter().all(|j| j.result.is_ok()));
    assert!(recs.iter().any(|j| j.did_gpu_work()), "no job did GPU work");
    (cpu, gpu)
}

/// The worst difference of one output in units of its scale.
#[derive(Clone, Copy, Debug, Default)]
struct Diff {
    max: f32,
    rms: f32,
    outliers: u64,
}

fn compare(label: &str, port: &str, cpu: &Field, gpu: &Field) -> Diff {
    assert_eq!(cpu.region, gpu.region, "{label} {port}");
    assert!(gpu.all_finite(), "{label} {port}: not finite");
    let scale = if port == "height" { span() } else { 1.0 };
    let rep = TILE_TOL.compare(cpu.data(), gpu.data(), scale);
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

fn hydro_params() -> Params {
    Params::defaults(node::HYDRO_SPEC.params).with("iterations", ParamValue::Int(20))
}

fn cut_params() -> Params {
    Params::defaults(node::CUT_SPEC.params).with("iterations", ParamValue::Int(20))
}

/// The parameter sets of the node tests: label, type id, params, inputs.
fn param_sets() -> Vec<(&'static str, &'static str, Params, Inputs)> {
    let h = node::HYDRO_SPEC.type_id;
    vec![
        ("hydraulic defaults", h, hydro_params(), Inputs::default()),
        (
            "hydraulic, hardness and area, no droplets",
            h,
            hydro_params()
                .with("droplets", ParamValue::Float(0.0))
                .with("incision", ParamValue::Float(3.0)),
            Inputs {
                hardness: true,
                area: true,
            },
        ),
        (
            "hydraulic, bedrock from elevation and slope",
            h,
            hydro_params().with("bedrock_mode", ParamValue::Enum("auto".into())),
            Inputs::default(),
        ),
        (
            "hydraulic, discharge and momentum (HL23)",
            h,
            hydro_params()
                .with("droplet_flow", ParamValue::Enum("rivers".into()))
                .with("river_rounds", ParamValue::Int(2)),
            Inputs::default(),
        ),
        (
            "cut deepen defaults",
            node::CUT_SPEC.type_id,
            cut_params(),
            Inputs::default(),
        ),
    ]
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

/// Rough test terrain of `w x h` cells: a tilted plane, a valley and hashed noise.
fn rough(w: usize, h: usize) -> Vec<f32> {
    (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            200.0 - 1.5 * x
                + 0.04 * (y - h as f32 / 2.0).powi(2)
                + 6.0 * hash_unit(7, 1, x as i64, y as i64, 0)
        })
        .collect()
}

/// `steps` of the loop `job` on the device through the kernel's offload.
fn on_gpu(exec: &Arc<WgpuExecutor>, job: &JacobiJob<'_>, state: &[f32]) -> Vec<f32> {
    let mut s = state.to_vec();
    on_device(exec, |gx| {
        let mut off = GpuOffload::new(gx);
        assert!(off.jacobi(job, &mut s).unwrap());
        assert_eq!(off.loops(), 1);
    });
    s
}

// ---- tests ----------------------------------------------------------------------------------

/// Rule 12 through the testkit runner (all checks, tier from `TERRANE_TIER`), both kernels.
#[test]
fn rule_12() {
    let report = check_gpu_kernels(
        terrane_pack_erosion::register,
        attach_both,
        Tier::from_env(),
    );
    println!("{}", report.summary());
    if let Some(why) = &report.skipped {
        println!("skipped: {why}");
        return;
    }
    report.assert_ok();
    for type_id in [node::HYDRO_SPEC.type_id, node::CUT_SPEC.type_id] {
        let kr = report
            .kernels
            .iter()
            .find(|k| k.type_id == type_id)
            .expect("kernel checked");
        for c in Check::ALL {
            assert!(kr.passed(c), "{type_id} {c:?}:\n{}", kr.summary());
        }
    }
}

/// The two loops on the GPU against the pack's CPU functions.
#[test]
fn loops_match_the_cpu() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let (w, h) = (97usize, 83usize);
    let g = Grid { w, h, px: 4.0 };
    let n = w * h;
    let hs = rough(w, h);
    let sqrt_a: Vec<f32> = (0..n)
        .map(|i| 30.0 + 400.0 * hash_unit(2, 2, (i % w) as i64, (i / w) as i64, 0))
        .collect();
    let kdt = vec![0.004f32; n];
    let dirs: Vec<[f32; 2]> = (0..n).map(|_| [0.8, 0.6]).collect();
    let flat: Vec<f32> = dirs.iter().flatten().copied().collect();
    let area: Vec<f32> = (0..n)
        .map(|i| hash_unit(3, 3, (i % w) as i64, (i / w) as i64, 0))
        .collect();
    // incision
    let consts = incise_consts(g);
    let inputs: [&[f32]; 3] = [&sqrt_a, &kdt, &flat];
    let job = JacobiJob {
        id: INCISE_LOOP,
        w,
        h,
        consts: &consts,
        inputs: &inputs,
        steps: 8,
    };
    let gpu = on_gpu(&exec, &job, &hs);
    let cpu = incise(g, &hs, &sqrt_a, &kdt, &dirs, 8, |_| Ok(())).unwrap();
    let rep = TILE_TOL.compare(&cpu, &gpu, span());
    let equal = cpu.iter().zip(&gpu).filter(|(a, b)| a == b).count();
    let cut = cpu.iter().zip(&hs).filter(|(a, b)| a != b).count();
    println!(
        "incise: max {:.3e} m, rms {:.3e} m; {cut} cells cut, {equal} of {n} bit-equal",
        rep.max_abs, rep.rms
    );
    assert!(cut > n / 2, "too little cut for a test");
    assert!(rep.pass && rep.max_abs < 1e-3);
    // relaxation, with and without a floor
    let floor: Vec<f32> = hs.iter().map(|v| v - 0.5).collect();
    for with_floor in [false, true] {
        let consts = relax_consts(g, 0.3, RELAX_RATE, with_floor);
        let mut inputs: Vec<&[f32]> = vec![&area];
        if with_floor {
            inputs.push(&floor);
        }
        let job = JacobiJob {
            id: RELAX_LOOP,
            w,
            h,
            consts: &consts,
            inputs: &inputs,
            steps: 8,
        };
        let gpu = on_gpu(&exec, &job, &hs);
        let fl = with_floor.then_some(&floor[..]);
        let cpu = relax_with_floor(
            g,
            &hs,
            0.3,
            RELAX_RATE,
            Some(&area),
            8,
            fl,
            None,
            |_| Ok(()),
        )
        .unwrap();
        let rep = TILE_TOL.compare(&cpu, &gpu, span());
        let moved = cpu.iter().zip(&hs).filter(|(a, b)| a != b).count();
        let (sc, sg): (f64, f64) = (
            cpu.iter().map(|v| f64::from(*v)).sum(),
            gpu.iter().map(|v| f64::from(*v)).sum(),
        );
        println!(
            "relax (floor {with_floor}): max {:.3e} m, rms {:.3e} m; {moved} cells moved; sums {sc:.6e} vs {sg:.6e}",
            rep.max_abs, rep.rms
        );
        assert!(moved > n / 4, "too little moved for a test");
        assert!(rep.pass && rep.max_abs < 1e-3);
        assert!((sg - sc).abs() / sc.abs() < 1e-6);
        if with_floor {
            let mut clamped = gpu.clone();
            clamp_to_floor(&mut clamped, &floor);
            assert_eq!(clamped, gpu, "the GPU result is on the floor");
        }
    }
}

/// The nodes through the engine, CPU against strict GPU, 4x above S: every output within the
/// tolerance, the drainage outputs bit-equal, the stream overlap of rule 4, the volume.
#[test]
fn node_matches_the_cpu() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    // grid 2048 (8 m); S 512 (4x above S)
    let ctx = 512u32;
    let world = WorldInfo::default();
    let px = world.px_for_res(2048);
    let r = Region::on_grid(px, 801, 537, 160, 144);
    let mut worst: BTreeMap<String, Diff> = BTreeMap::new();
    for (label, type_id, p, inp) in param_sets() {
        let t = Instant::now();
        let (cpu, gpu) = both(&exec, type_id, &p, inp, r, ctx);
        assert_eq!(
            cpu.keys().collect::<Vec<_>>(),
            gpu.keys().collect::<Vec<_>>()
        );
        for (port, c) in &cpu {
            let d = compare(label, port, c, &gpu[port]);
            let e = worst.entry(port.clone()).or_default();
            *e = Diff {
                max: e.max.max(d.max),
                rms: e.rms.max(d.rms),
                outliers: e.outliers.max(d.outliers),
            };
        }
        // the drainage comes from prepare: bit-equal
        for port in ["flow", "flow_dir", "sediment", "soil_flow", "masks/flow"] {
            if let Some(c) = cpu.get(port) {
                assert_eq!(
                    c.data(),
                    gpu[port].data(),
                    "{label} `{port}` must be bit-equal"
                );
            }
        }
        // volume: the height sums agree within 1e-4 relative
        let (sc, sg) = (sum(&cpu["height"]), sum(&gpu["height"]));
        let rel = (sg - sc).abs() / sc.abs().max(1.0);
        println!(
            "{label}: height sum {sc:.6e} vs {sg:.6e}, relative {rel:.2e} ({:.1} s)",
            t.elapsed().as_secs_f64()
        );
        assert!(rel < 1e-4, "{label}: volume {rel}");
        assert!(
            cpu["height"].data() != gpu["height"].data(),
            "{label}: the GPU loops changed nothing"
        );
    }
    println!("worst per output: {worst:?}");
}

/// Rule 4's structural test on the GPU path: the CPU stream mask of the whole world at half the
/// resolution (S halved too, as in the conformance harness), dilated by
/// `STREAM_OVERLAP_DILATE` cells, covers at least 80 % of the streams of the GPU result (2x
/// above S, so the GPU loops run).
#[test]
fn stream_overlap_holds_on_the_gpu_path() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let world = WorldInfo::default();
    let whole = |grid: u32| world.grid_region(grid);
    for (label, type_id, p, inp) in param_sets() {
        let (g, id) = graph(type_id, &p, inp);
        let (fx, o) = gpu_opts(&exec, opts(128));
        let fine = eval(&engine(), &g, id, type_id, whole(256), &o);
        assert!(fx.records().iter().any(|j| j.did_gpu_work()));
        let half = eval(&engine(), &g, id, type_id, whole(128), &opts(64));
        let streams = fine["flow"].data().iter().filter(|v| **v > 0.5).count();
        let cover =
            stream_overlap(&half["flow"], &fine["flow"], 0.5, STREAM_OVERLAP_DILATE).unwrap();
        println!("{label}: {streams} stream pixels, overlap {cover:.3}");
        assert!(streams > 50, "{label}: too few streams for a test");
        assert!(cover >= 0.8, "{label}: stream overlap {cover}");
    }
}

/// A long loop stops at the next checkpoint after a cancel.
#[test]
fn cancel_between_batches() {
    let Some((_g, exec)) = runner::serial_device() else {
        return;
    };
    let n = 384usize;
    let g = Grid {
        w: n,
        h: n,
        px: 2.0,
    };
    let hs = rough(n, n);
    let area = vec![1.0f32; n * n];
    let consts = relax_consts(g, 0.3, RELAX_RATE, false);
    let inputs: [&[f32]; 1] = [&area];
    let job = |steps| JacobiJob {
        id: RELAX_LOOP,
        w: n,
        h: n,
        consts: &consts,
        inputs: &inputs,
        steps,
    };
    // warm up (pipeline compiled)
    on_gpu(&exec, &job(1), &hs);
    let cancel = Arc::new(AtomicCancel::<std::sync::atomic::AtomicBool>::new());
    let c2 = cancel.clone();
    let h = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        c2.cancel();
        Instant::now()
    });
    let mut s = hs.clone();
    let long = job(5000);
    let mut run = |gx: &mut dyn GpuCtx| {
        let mut off = GpuOffload::new(gx);
        let r = off.jacobi(&long, &mut s);
        off.finish(r.map(|_| ()))
    };
    let res = exec.run_cancellable(256 << 20, cancel.as_ref(), &mut run);
    let done = Instant::now();
    let at = h.join().unwrap();
    let latency = done.saturating_duration_since(at);
    println!(
        "returned {:.1} ms after the cancel",
        latency.as_secs_f64() * 1e3
    );
    assert_eq!(res, Err(GpuError::Cancelled));
    assert!(latency < Duration::from_secs(1), "{latency:?}");
    // the device is usable afterwards
    on_gpu(&exec, &job(1), &hs);
}
