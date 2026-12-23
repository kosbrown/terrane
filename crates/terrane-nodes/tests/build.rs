//! B2: the build driver on real node chains (`tests/fixtures/m2/chain-*.terrane`, with Output
//! nodes added by the test).
//!
//! The quick test builds the alpine chain at 256 pixels with every output kind (16-bit PNG
//! height, colour PNG, f32 RAW, terrain mesh, water-surface mesh, point cloud) and checks
//! tiled against direct. The ignored tests are the measurements of the B2 handoff:
//!
//! ```sh
//! # one size per process, so the peak RSS (VmHWM) belongs to that build
//! B2_RES=16384 cargo test --release -p terrane-nodes --test build -- --ignored --nocapture build_size
//! cargo test --release -p terrane-nodes --test build -- --ignored --nocapture tiled_equals_direct_at_4096
//! cargo test --release -p terrane-nodes --test build -- --ignored --nocapture kill_and_resume
//! ```
//!
//! `B2_GRAPH` (alpine, canyon, dunes), `B2_TILE` (2048), `B2_CTX` (4096), `B2_THREADS` (all
//! cores), `B2_BUDGET_MB` (6144) and `B2_KEEP=dir` (keep the output) tune `build_size`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use terrane_core::build::driver::{BuildOptions, BuildOutcome, BuildReport, run_build};
use terrane_core::build::plan::{BuildInput, BuildPlan};
use terrane_core::build::profile::BuildProfile;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::CancelToken;
use terrane_core::graph::{Edge, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::io::manifest::ExportManifest;
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

const MIB: u64 = 1 << 20;
/// Tiled against direct: largest height difference as a fraction of the world height range.
const HEIGHT_TOL: f64 = 1e-3;
/// Tiled against direct: the fraction of colour values that may differ by more than 1e-3
/// (colours after discrete outputs such as water type, rule 3 outlier style).
const COLOUR_OUTLIERS: f64 = 1e-2;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    Arc::new(r)
}

fn env_u32(k: &str, d: u32) -> u32 {
    std::env::var(k)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(d)
}

fn load(name: &str) -> Project {
    std::env::set_current_dir(root()).unwrap();
    let p = root().join(format!("tests/fixtures/m2/chain-{name}.terrane"));
    Project::load(&p).unwrap().project
}

fn label_id(doc: &Project, label: &str) -> NodeId {
    *doc.graph
        .nodes
        .iter()
        .find(|(_, n)| n.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("no node {label}"))
        .0
}

/// Adds an Output node; `wires` are `(from label, from port, Output input)`.
fn add_output(
    doc: &mut Project,
    name: &str,
    wires: &[(&str, &str, &str)],
    opts: &[(&str, &str)],
) -> NodeId {
    let mut n = NodeDoc::new("basic.output");
    n.params.set("name", ParamValue::Text(name.into()));
    for (k, v) in opts {
        n.params.set(*k, ParamValue::Enum((*v).into()));
    }
    let id = doc.graph.add_node(n);
    for (label, port, input) in wires {
        let from = label_id(doc, label);
        doc.graph
            .connect(Edge {
                from: PortRef::new(from, port),
                to: PortRef::new(id, input),
                slot: 0,
            })
            .unwrap();
    }
    id
}

/// The last height and colour node of each chain.
fn ends(name: &str) -> (&'static str, &'static str) {
    match name {
        "alpine" => ("Snow Cover", "Water Tint"),
        "canyon" => ("Gully Carve", "Canyon Colour"),
        "dunes" => ("Wind Sand", "Sand Colour"),
        other => panic!("unknown chain {other}"),
    }
}

/// A chain with an f32 RAW height and an f32 OpenEXR colour (exact files for comparisons) and
/// a 16-bit PNG height.
fn chain_with_outputs(name: &str) -> Project {
    let mut doc = load(name);
    let (h, c) = ends(name);
    add_output(
        &mut doc,
        "height",
        &[(h, "height", "height")],
        &[("format", "raw"), ("depth", "f32")],
    );
    add_output(
        &mut doc,
        "height16",
        &[(h, "height", "height")],
        &[("format", "png"), ("depth", "u16")],
    );
    add_output(
        &mut doc,
        "color",
        &[(c, "color", "color")],
        &[("port", "color"), ("format", "exr"), ("depth", "f32")],
    );
    doc
}

struct Rig {
    exec: ParallelExecutor,
    threads: u32,
    budget: u64,
}

fn rig(threads: u32, budget: u64) -> Rig {
    let engine = Engine::new(registry(), Budget::new(budget));
    Rig {
        exec: ParallelExecutor::new(Arc::new(engine)),
        threads,
        budget,
    }
}

fn plan(r: &Rig, doc: &Project, g: &GraphSnapshot, profile: &BuildProfile) -> BuildPlan {
    BuildPlan::new(&BuildInput {
        engine: r.exec.engine(),
        graph: g,
        world: doc.world.clone(),
        resources: doc.resource_table(),
        profile,
        threads: r.threads,
        compute: None,
        budget: r.budget,
        variant: 0,
    })
    .unwrap()
}

fn profile(res: u32, tile: u32, ctx: u32) -> BuildProfile {
    BuildProfile {
        tile,
        ..BuildProfile::new("test", res, ctx)
    }
}

fn build(r: &Rig, doc: &Project, p: &BuildPlan, out: &Path, resume: bool) -> BuildReport {
    let g = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = BuildOptions {
        out_dir: out.to_path_buf(),
        resume,
        keep_scratch: std::env::var("B2_KEEP").is_ok(),
        ..BuildOptions::default()
    };
    let rep = run_build(&r.exec, &g, p, &opts, &CancelToken::new()).unwrap();
    assert_eq!(rep.outcome, BuildOutcome::Complete);
    rep
}

fn raw_f32(path: &Path) -> Vec<f32> {
    terrane_core::io::raw::read_raw(path).unwrap().values()
}

fn exr(path: &Path) -> Vec<f32> {
    terrane_core::io::image_in::read_image(path).unwrap().data
}

/// Largest absolute difference divided by `scale`.
fn max_rel(a: &[f32], b: &[f32], scale: f32) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(x, y)| f64::from((x - y).abs()))
        .fold(0.0, f64::max)
        / f64::from(scale)
}

/// Fraction of values that differ by more than `tol`, and the first such index.
fn outliers(a: &[f32], b: &[f32], tol: f32) -> (f64, Option<usize>) {
    let bad: Vec<usize> = (0..a.len())
        .filter(|&i| (a[i] - b[i]).abs() > tol)
        .collect();
    (
        bad.len() as f64 / a.len().max(1) as f64,
        bad.first().copied(),
    )
}

fn manifest_files(dir: &Path) -> Vec<(String, String)> {
    ExportManifest::read(dir)
        .unwrap()
        .files
        .into_iter()
        .map(|f| (f.path, f.blake3))
        .collect()
}

/// Peak resident memory of this process (VmHWM) in bytes.
fn peak_rss() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
        .map_or(0, |kb| kb * 1024)
}

fn cores() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u32)
}

#[test]
fn every_output_kind_is_written_and_tiled_matches_direct() {
    let mut doc = chain_with_outputs("alpine");
    add_output(
        &mut doc,
        "terrain",
        &[("Snow Cover", "height", "height")],
        &[("format", "obj")],
    );
    add_output(
        &mut doc,
        "water",
        &[
            ("Water Bodies", "water_surface", "height"),
            ("Water Bodies", "water", "mask"),
        ],
        &[("format", "ply_mesh")],
    );
    let mut cover = NodeDoc::new("life.plant_cover");
    cover.label = Some("Cover".into());
    let cover = doc.graph.add_node(cover);
    let snow = label_id(&doc, "Snow Cover");
    doc.graph
        .connect(Edge {
            from: PortRef::new(snow, "height"),
            to: PortRef::new(cover, "height"),
            slot: 0,
        })
        .unwrap();
    add_output(
        &mut doc,
        "plants",
        &[("Cover", "points", "points")],
        &[("port", "points"), ("format", "ply_points")],
    );
    let g = GraphSnapshot::new(doc.graph.clone(), 0);
    let r = rig(cores(), 2048 * MIB);
    let tmp = tempfile::tempdir().unwrap();
    let direct = tmp.path().join("direct");
    let p = plan(&r, &doc, &g, &profile(256, 256, 256));
    assert!(p.direct);
    let rep = build(&r, &doc, &p, &direct, false);
    let names: Vec<&str> = rep.files.iter().map(|f| f.rel.as_str()).collect();
    assert_eq!(
        names,
        [
            "height.r32",
            "height16.png",
            "color.exr",
            "terrain.obj",
            "water.ply",
            "plants.ply"
        ]
    );
    for f in &rep.files {
        assert!(
            direct.join(&f.rel).metadata().unwrap().len() > 0,
            "{}",
            f.rel
        );
    }
    let tiled = tmp.path().join("tiled");
    let p = plan(&r, &doc, &g, &profile(256, 64, 256));
    assert!(!p.direct);
    build(&r, &doc, &p, &tiled, false);
    let span = doc.world.height_range.1 - doc.world.height_range.0;
    let dh = max_rel(
        &raw_f32(&direct.join("height.r32")),
        &raw_f32(&tiled.join("height.r32")),
        span,
    );
    let dc = max_rel(
        &exr(&direct.join("color.exr")),
        &exr(&tiled.join("color.exr")),
        1.0,
    );
    let (frac, first) = outliers(
        &exr(&direct.join("color.exr")),
        &exr(&tiled.join("color.exr")),
        1e-3,
    );
    eprintln!(
        "alpine 256: tiled against direct: height {dh:.2e} of the range, colour {dc:.2e} \
         ({frac:.2e} of the values above 1e-3, first {first:?})"
    );
    assert!(dh < HEIGHT_TOL, "height {dh}");
    assert!(frac < COLOUR_OUTLIERS, "colour outliers {frac}");
}

/// A region build plans the same refine levels as the whole-world build (both count pixels
/// across the world), with refine bytes for its share of the world only.
#[test]
fn region_builds_plan_the_refine_levels_of_the_build_resolution() {
    use glam::DVec2;
    use terrane_core::region::DRect;
    const RES: u32 = 8192;
    const SIM_RES: u32 = 1024;
    let doc = chain_with_outputs("alpine");
    let g = GraphSnapshot::new(doc.graph.clone(), 0);
    let r = rig(1, 6144 * MIB);
    let whole = plan(&r, &doc, &g, &profile(RES, 2048, SIM_RES));
    let mut quarter = profile(RES, 2048, SIM_RES);
    let world = doc.world.rect;
    let mid = (world.min + world.max) * 0.5;
    quarter.region = Some(DRect::new(world.min, DVec2::new(mid.x, mid.y)));
    let part = plan(&r, &doc, &g, &quarter);
    let levels = |p: &BuildPlan| -> Vec<(NodeId, Vec<u32>)> {
        p.nodes
            .iter()
            .filter(|(_, n)| n.sim_res.is_some())
            .map(|(id, n)| (*id, n.refine_levels.clone()))
            .collect()
    };
    assert!(
        levels(&whole).iter().any(|(_, l)| !l.is_empty()),
        "{:?}",
        levels(&whole)
    );
    assert_eq!(levels(&part), levels(&whole));
    let (w, q) = (whole.estimate.refine_bytes, part.estimate.refine_bytes);
    assert!(
        q > 0 && q * 4 <= w + 4 && q * 4 + 4 >= w,
        "quarter {q}, whole {w}"
    );
}

#[test]
#[ignore = "measurement; see the module docs"]
fn build_size() {
    let name = std::env::var("B2_GRAPH").unwrap_or_else(|_| "alpine".into());
    let res = env_u32("B2_RES", 1024);
    let doc = chain_with_outputs(&name);
    let g = GraphSnapshot::new(doc.graph.clone(), 0);
    let r = rig(
        env_u32("B2_THREADS", cores()),
        u64::from(env_u32("B2_BUDGET_MB", 6144)) * MIB,
    );
    let p = plan(
        &r,
        &doc,
        &g,
        &profile(res, env_u32("B2_TILE", 2048), env_u32("B2_CTX", 4096)),
    );
    let keep = std::env::var("B2_KEEP").ok().map(PathBuf::from);
    let tmp = tempfile::tempdir().unwrap();
    let out = keep.unwrap_or_else(|| tmp.path().join("out"));
    let t0 = Instant::now();
    let rep = build(&r, &doc, &p, &out, false);
    let secs = t0.elapsed().as_secs_f64();
    let e = &p.estimate;
    eprintln!(
        "B2 {name} {res}: {secs:.1} s (estimate {:.1} s), {} requests, {} prepares, tiles {} ({} blocks, direct {}), \
         workers {}, peak RSS {} MiB (estimate {} MiB, budget {} MiB), scratch peak {} MiB \
         (estimate {} MiB), output {} MiB (estimate {} MiB)",
        e.seconds,
        rep.requests,
        rep.prepares,
        rep.tiles_total,
        p.blocks.len(),
        p.direct,
        e.workers,
        peak_rss() / MIB,
        e.peak_bytes / MIB,
        e.budget / MIB,
        rep.peak_scratch_bytes / MIB,
        e.scratch_bytes / MIB,
        rep.files
            .iter()
            .map(|f| out.join(&f.rel).metadata().map_or(0, |m| m.len()))
            .sum::<u64>()
            / MIB,
        e.output_bytes / MIB,
    );
    assert!(e.scratch_bytes >= rep.peak_scratch_bytes);
}

#[test]
#[ignore = "measurement at 4096 (three chains); see the module docs"]
fn tiled_equals_direct_at_4096() {
    for name in ["alpine", "canyon", "dunes"] {
        let doc = chain_with_outputs(name);
        let g = GraphSnapshot::new(doc.graph.clone(), 0);
        let r = rig(cores(), 6144 * MIB);
        let tmp = tempfile::tempdir().unwrap();
        let ctx = env_u32("B2_CTX", 2048);
        let (a, b) = (tmp.path().join("direct"), tmp.path().join("tiled"));
        let t0 = Instant::now();
        let pd = plan(&r, &doc, &g, &profile(4096, 4096, ctx));
        assert!(pd.direct);
        build(&r, &doc, &pd, &a, false);
        let td = t0.elapsed();
        let r = rig(cores(), 6144 * MIB);
        let t0 = Instant::now();
        let pt = plan(&r, &doc, &g, &profile(4096, 2048, ctx));
        build(&r, &doc, &pt, &b, false);
        let tt = t0.elapsed();
        let span = doc.world.height_range.1 - doc.world.height_range.0;
        let dh = max_rel(
            &raw_f32(&a.join("height.r32")),
            &raw_f32(&b.join("height.r32")),
            span,
        );
        let (ca, cb) = (exr(&a.join("color.exr")), exr(&b.join("color.exr")));
        let dc = max_rel(&ca, &cb, 1.0);
        let (frac, _) = outliers(&ca, &cb, 1e-3);
        eprintln!(
            "B2 {name} 4096: direct {:.1} s, tiled {:.1} s; height {dh:.2e} of the range, \
             colour max {dc:.2e}, {frac:.2e} of the colour values above 1e-3",
            td.as_secs_f64(),
            tt.as_secs_f64()
        );
        assert!(dh < HEIGHT_TOL, "{name}: height {dh}");
        assert!(frac < COLOUR_OUTLIERS, "{name}: colour outliers {frac}");
    }
}

/// The child of [`kill_and_resume`]: builds into `B2_CHILD_OUT` until it is killed.
#[test]
#[ignore = "child process of kill_and_resume"]
fn kill_child() {
    let Ok(out) = std::env::var("B2_CHILD_OUT") else {
        return;
    };
    let (doc, r, p) = resume_case();
    build(&r, &doc, &p, Path::new(&out), false);
}

fn resume_case() -> (Project, Rig, BuildPlan) {
    let doc = chain_with_outputs("alpine");
    let g = GraphSnapshot::new(doc.graph.clone(), 0);
    let r = rig(cores(), 4096 * MIB);
    let res = env_u32("B2_RES", 2048);
    let p = plan(
        &r,
        &doc,
        &g,
        &profile(res, env_u32("B2_TILE", res / 4), env_u32("B2_CTX", 1024)),
    )
    .with_block_px(env_u32("B2_BLOCK", res / 2));
    (doc, r, p)
}

/// Runs [`kill_child`] in a new process that builds into `out`.
fn child_build(out: &Path) -> std::process::Child {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "kill_child", "--nocapture"])
        .env("B2_CHILD_OUT", out)
        .spawn()
        .unwrap()
}

fn journal_tiles(out: &Path) -> usize {
    let j = out.join(".terrane-build/journal.jsonl");
    std::fs::read_to_string(j)
        .map(|s| s.lines().filter(|l| l.contains(r#""t":"tile""#)).count())
        .unwrap_or(0)
}

#[test]
#[ignore = "kills a child build mid-way and resumes it; see the module docs"]
fn kill_and_resume() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = std::env::var("B2_KEEP").map_or_else(|_| tmp.path().to_path_buf(), PathBuf::from);
    let whole = dir.join("whole");
    let killed = dir.join("killed");
    // Both first builds run in child processes, so only one build holds memory at a time.
    let t0 = Instant::now();
    let status = child_build(&whole).wait().unwrap();
    assert!(status.success(), "the uninterrupted build failed");
    eprintln!(
        "B2 uninterrupted build: {:.1} s",
        t0.elapsed().as_secs_f64()
    );
    let (doc, _, p) = resume_case();
    let mut child = child_build(&killed);
    let total = p.tiles.len() * 3;
    let deadline = Instant::now() + Duration::from_secs(1800);
    while journal_tiles(&killed) < total / 2 {
        assert!(Instant::now() < deadline, "the child did not progress");
        assert!(child.try_wait().unwrap().is_none(), "the child ended early");
        std::thread::sleep(Duration::from_millis(20));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    let before = journal_tiles(&killed);
    eprintln!("B2 child killed after {before} of {total} tiles");
    assert!(before < total);

    let (_, r, _) = resume_case();
    let t0 = Instant::now();
    let rep = build(&r, &doc, &p, &killed, true);
    eprintln!(
        "B2 resume: {:.1} s, {} tiles skipped, {} written",
        t0.elapsed().as_secs_f64(),
        rep.tiles_skipped,
        rep.tiles_written
    );
    assert!(rep.tiles_skipped as usize >= before.saturating_sub(1));
    assert_eq!(manifest_files(&whole), manifest_files(&killed));
}

#[test]
#[ignore = "measurement: cancel latency on the alpine chain"]
fn cancel_latency() {
    let doc = chain_with_outputs("alpine");
    let g = GraphSnapshot::new(doc.graph.clone(), 0);
    let r = rig(cores(), 4096 * MIB);
    let p = plan(&r, &doc, &g, &profile(1024, 256, 1024));
    let tmp = tempfile::tempdir().unwrap();
    let opts = BuildOptions {
        out_dir: tmp.path().join("out"),
        ..BuildOptions::default()
    };
    let mut worst = Duration::ZERO;
    for wait in [2, 6, 12] {
        let cancel = CancelToken::new();
        let c = cancel.clone();
        let fired = std::thread::scope(|s| {
            let h = s.spawn(|| run_build(&r.exec, &g, &p, &opts, &cancel));
            std::thread::sleep(Duration::from_secs(wait));
            let t0 = Instant::now();
            c.cancel();
            let rep = h.join().unwrap().unwrap();
            (t0.elapsed(), rep.outcome)
        });
        eprintln!(
            "B2 cancel after {wait} s: returned in {:?} ({:?})",
            fired.0, fired.1
        );
        worst = worst.max(fired.0);
    }
    assert!(worst <= Duration::from_millis(250), "worst {worst:?}");
}
