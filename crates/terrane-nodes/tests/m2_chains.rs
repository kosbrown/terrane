//! M2 verification: realistic node chains as fixture projects (`tests/fixtures/m2/chain-*.terrane`).
//!
//! The quick test loads each chain, checks its graph against the full registry and evaluates
//! every listed output at 64 px with a small context resolution (later templates reuse these
//! projects). The ignored test renders the outputs for a visual review:
//!
//! ```sh
//! M2_CHAIN_OUT=/some/dir M2_CHAIN_RES=1024 M2_CHAIN_CTX=1024 \
//!   cargo test -p terrane-nodes --test m2_chains -- --ignored --nocapture
//! ```
//!
//! `M2_CHAIN_TILED=1` forces the tiled path (2048 px tiles, `M2_CHAIN_TILE` to change,
//! `M2_CHAIN_WINDOW` tiles in flight); `M2_CHAIN_ONLY=alpine` picks one chain,
//! `M2_CHAIN_PORTS=alpine-snow-cover-height,...` some outputs; `M2_CHAIN_BUDGET_MB` sets the
//! memory budget (3072). Each output is written as `<chain>-<label>-<port>.f32` (little-endian
//! f32, row 0 = south, channels interleaved) with a `.json` header (size, kind, pixel size,
//! seconds); the time and the peak memory of the process so far go to stderr.
//!
//! The chains (M2 verification, lens "terrain"):
//!
//! - `alpine`: Foothills noise -> Landform Range -> Hydraulic Erosion -> Thermal Erosion ->
//!   River Channel -> Water Bodies -> Snow Cover -> Palette Map (natural, with the flow) ->
//!   Water Tint. 16 km world.
//! - `dunes`: Desert Floor noise -> Wind Sand -> Palette Map. 8 km world.
//! - `canyon`: Plateau noise -> Landform Gorge -> Rock Layers -> Step Terraces -> Gully Carve
//!   -> Palette Map (natural). 8 km world.
//! - `import`: Import of `tests/fixtures/m2/N09-files/heightmap16.png` (the path is relative to
//!   the repository root) -> Hydraulic Erosion -> Thermal Erosion -> Water Bodies (no sea).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::tiled::{self, TiledOpts};
use terrane_core::graph::{GraphSnapshot, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

/// The chains and the outputs each one is checked and rendered with.
const CHAINS: &[(&str, &[(&str, &str)])] = &[
    (
        "alpine",
        &[
            ("Mountain Range", "height"),
            ("Hydraulic Erosion", "height"),
            ("Hydraulic Erosion", "flow"),
            ("Hydraulic Erosion", "deposit"),
            ("Thermal Erosion", "height"),
            ("River Channel", "height"),
            ("River Channel", "water"),
            ("Water Bodies", "water_depth"),
            ("Water Bodies", "streams"),
            ("Snow Cover", "height"),
            ("Snow Cover", "snow"),
            ("Water Tint", "color"),
        ],
    ),
    (
        "dunes",
        &[
            ("Wind Sand", "height"),
            ("Wind Sand", "sand_depth"),
            ("Sand Colour", "color"),
        ],
    ),
    (
        "canyon",
        &[
            ("Canyon", "height"),
            ("Rock Layers", "height"),
            ("Step Terraces", "height"),
            ("Gully Carve", "height"),
            ("Canyon Colour", "color"),
        ],
    ),
    (
        "import",
        &[
            ("Heightmap", "height"),
            ("Hydraulic Erosion", "height"),
            ("Hydraulic Erosion", "flow"),
            ("Thermal Erosion", "height"),
            ("Water Bodies", "water_depth"),
        ],
    ),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    Arc::new(r)
}

fn load(name: &str) -> Project {
    // Import paths in the fixtures are relative to the repository root.
    std::env::set_current_dir(root()).unwrap();
    let p = root().join(format!("tests/fixtures/m2/chain-{name}.terrane"));
    let loaded = Project::load(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    assert!(
        loaded.report.warnings.is_empty(),
        "{name}: {:?}",
        loaded.report.warnings
    );
    loaded.project
}

fn label_id(doc: &Project, label: &str) -> NodeId {
    *doc.graph
        .nodes
        .iter()
        .find(|(_, n)| n.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("no node {label}"))
        .0
}

fn eval(
    exec: &ParallelExecutor,
    doc: &Project,
    target: &PortRef,
    res: u32,
    ctx: u32,
    tiled_px: Option<u32>,
) -> Data {
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = EvalOpts {
        world: doc.world.clone(),
        resources: doc.resource_table(),
        threads: Some(std::thread::available_parallelism().map_or(1, |n| n.get() as u32)),
        ..EvalOpts::build(ctx)
    };
    let window = std::env::var("M2_CHAIN_WINDOW")
        .ok()
        .and_then(|v| v.parse().ok());
    let topts = TiledOpts {
        tile_px: tiled_px.unwrap_or(2048),
        force: tiled_px.is_some(),
        window,
        ..TiledOpts::default()
    };
    let out = tiled::evaluate(
        exec,
        &snap,
        target,
        doc.world.grid_region(res),
        &opts,
        &topts,
        &CancelToken::new(),
    );
    match out.result {
        Ok(d) => d,
        Err(e) => panic!("{target:?}: {e:?} {:?}", out.report.status),
    }
}

fn finite_field(d: &Data, what: &str) {
    let f = d
        .as_field()
        .unwrap_or_else(|| panic!("{what}: not a field"));
    let bad = f.data().iter().filter(|v| !v.is_finite()).count();
    assert_eq!(bad, 0, "{what}: {bad} values are not finite");
}

#[test]
fn chains_load_check_and_evaluate() {
    let reg = registry();
    let exec = ParallelExecutor::new(Arc::new(Engine::new(reg.clone(), Budget::new(1 << 30))));
    for (name, outputs) in CHAINS {
        let doc = load(name);
        let issues = doc.graph.check(&reg);
        assert!(issues.is_empty(), "{name}: {issues:?}");
        for (label, port) in *outputs {
            let t = PortRef::new(label_id(&doc, label), port);
            let d = eval(&exec, &doc, &t, 64, 128, None);
            finite_field(&d, &format!("{name} {label}:{port}"));
        }
    }
}

#[test]
#[ignore = "renders the chains for a visual review; see the module docs"]
fn render_chains() {
    let out = PathBuf::from(std::env::var("M2_CHAIN_OUT").expect("set M2_CHAIN_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let env_u32 = |k: &str, d: u32| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let res = env_u32("M2_CHAIN_RES", 1024);
    let ctx = env_u32("M2_CHAIN_CTX", 1024);
    let tiled_px = (std::env::var("M2_CHAIN_TILED").as_deref() == Ok("1"))
        .then(|| env_u32("M2_CHAIN_TILE", 2048));
    let only = std::env::var("M2_CHAIN_ONLY").ok();
    let reg = registry();
    let budget = u64::from(env_u32("M2_CHAIN_BUDGET_MB", 3072)) << 20;
    let exec = ParallelExecutor::new(Arc::new(Engine::new(reg, Budget::new(budget))));
    for (name, outputs) in CHAINS {
        if only
            .as_deref()
            .is_some_and(|o| !o.split(',').any(|x| x == *name))
        {
            continue;
        }
        let doc = load(name);
        for (label, port) in *outputs {
            let stem = format!("{name}-{}-{port}", label.to_lowercase().replace(' ', "-"));
            if let Ok(keep) = std::env::var("M2_CHAIN_PORTS")
                && !keep.split(',').any(|k| k == stem)
            {
                continue;
            }
            let t = PortRef::new(label_id(&doc, label), port);
            let t0 = Instant::now();
            let d = eval(&exec, &doc, &t, res, ctx, tiled_px);
            let f = d.as_field().unwrap();
            let mut bytes = Vec::with_capacity(f.data().len() * 4);
            for v in f.data() {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
            std::fs::write(out.join(format!("{stem}.f32")), bytes).unwrap();
            let hdr = format!(
                "{{\"w\":{},\"h\":{},\"channels\":{},\"kind\":\"{:?}\",\"px\":{},\"height_range\":[{},{}],\"tiled\":{},\"ctx\":{},\"secs\":{:.1}}}",
                f.w(),
                f.h(),
                f.channels,
                f.kind,
                f.region.px,
                doc.world.height_range.0,
                doc.world.height_range.1,
                tiled_px.unwrap_or(0),
                ctx,
                t0.elapsed().as_secs_f64()
            );
            std::fs::write(out.join(format!("{stem}.json")), hdr).unwrap();
            let hwm = std::fs::read_to_string("/proc/self/status")
                .ok()
                .and_then(|t| {
                    t.lines()
                        .find(|l| l.starts_with("VmHWM"))
                        .map(str::to_string)
                })
                .unwrap_or_default();
            eprintln!("{stem}: {:.1} s, {hwm}", t0.elapsed().as_secs_f64());
        }
    }
}
