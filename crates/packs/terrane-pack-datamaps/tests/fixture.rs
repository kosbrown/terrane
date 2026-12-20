//! N16: the fixture project `tests/fixtures/m2/N16.terrane` (every datamaps node on one
//! terrain).
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, and evaluates every output of every
//! datamaps node at 128 px (finite, in range). The terrain comes from `basic.noise` and
//! `basic.field_math` (a dev-dependency only: packs do not depend on each other at run time).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-datamaps --test fixture` rewrites the project.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::FieldKind;
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_testkit::golden::bless_requested;

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N16.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_datamaps::register(&mut r);
    Arc::new(r)
}

fn node(
    g: &mut GraphDoc,
    type_id: &str,
    label: &str,
    pos: [f32; 2],
    set: &[(&str, ParamValue)],
) -> NodeId {
    let mut n = NodeDoc::new(type_id);
    n.label = Some(label.to_string());
    n.pos = pos;
    for (k, v) in set {
        n.params.set(*k, v.clone());
    }
    g.add_node(n)
}

fn wire(g: &mut GraphDoc, from: NodeId, out: &str, to: NodeId, input: &str) {
    g.connect(Edge {
        from: PortRef::new(from, out),
        to: PortRef::new(to, input),
        slot: 0,
    })
    .unwrap();
}

fn f(v: f64) -> ParamValue {
    ParamValue::Float(v)
}

fn e(v: &str) -> ParamValue {
    ParamValue::Enum(v.into())
}

/// The N16 fixture: ridged mountains plus rolling hills ("Terrain"), and every datamaps node
/// on it. Labels are unique, so `terrane eval --node <label>` works.
///
/// Slope, Curvature (general, both signs) and "Ridge Crests" (plan curvature, convex only);
/// Occlusion; Sun Shadow (low evening sun from the west) and "Morning Shadow" (sun from the
/// time of day); Sun Exposure (summer day at 45 N); Soil Cover; Direction Hue (downhill
/// direction of the terrain) and "Soil from Slope" (Soil Cover with the slope mask wired as
/// sediment, which replaces the estimate).
pub fn project() -> Project {
    let mut p = Project::new("N16 data map nodes");
    let g = &mut p.graph;
    let mountains = node(
        g,
        "basic.noise",
        "Mountains",
        [0.0, 0.0],
        &[
            ("kind", e("ridged")),
            ("seed", ParamValue::Seed(23)),
            ("period", f(7000.0)),
            ("warp", f(800.0)),
            ("amplitude", f(2200.0)),
            ("base", f(300.0)),
        ],
    );
    let hills = node(
        g,
        "basic.noise",
        "Hills",
        [0.0, 160.0],
        &[
            ("seed", ParamValue::Seed(5)),
            ("period", f(2500.0)),
            ("amplitude", f(260.0)),
        ],
    );
    let terrain = node(
        g,
        "basic.field_math",
        "Terrain",
        [240.0, 80.0],
        &[("operation", e("add"))],
    );
    let slope = node(g, "datamaps.slope", "Slope", [480.0, 0.0], &[]);
    let curv = node(g, "datamaps.curvature", "Curvature", [480.0, 120.0], &[]);
    let crests = node(
        g,
        "datamaps.curvature",
        "Ridge Crests",
        [480.0, 240.0],
        &[
            ("kind", e("plan")),
            ("select", e("convex")),
            ("scale", f(80.0)),
            ("radius", f(150.0)),
        ],
    );
    let occl = node(g, "datamaps.occlusion", "Occlusion", [480.0, 360.0], &[]);
    let shadow = node(
        g,
        "datamaps.sun_shadow",
        "Sun Shadow",
        [480.0, 480.0],
        &[
            ("azimuth", ParamValue::Angle(285.0)),
            ("elevation", f(12.0)),
        ],
    );
    let morning = node(
        g,
        "datamaps.sun_shadow",
        "Morning Shadow",
        [480.0, 600.0],
        &[
            ("sun_from", e("time")),
            ("latitude", f(45.0)),
            ("day", ParamValue::Int(300)),
            ("hour", f(8.5)),
        ],
    );
    let exposure = node(
        g,
        "datamaps.sun_exposure",
        "Sun Exposure",
        [480.0, 720.0],
        &[("latitude", f(45.0)), ("day", ParamValue::Int(172))],
    );
    let soil = node(g, "datamaps.soil_cover", "Soil Cover", [480.0, 840.0], &[]);
    let hue = node(
        g,
        "datamaps.direction_hue",
        "Direction Hue",
        [480.0, 960.0],
        &[("full", f(0.6))],
    );
    let soil2 = node(
        g,
        "datamaps.soil_cover",
        "Soil from Slope",
        [720.0, 0.0],
        &[],
    );
    wire(g, mountains, "height", terrain, "a");
    wire(g, hills, "height", terrain, "b");
    for n in [
        slope, curv, crests, occl, shadow, morning, exposure, soil, hue, soil2,
    ] {
        wire(g, terrain, "height", n, "height");
    }
    wire(g, slope, "mask", soil2, "sediment");
    p
}

fn eval(
    engine: &Engine,
    snap: &GraphSnapshot,
    id: NodeId,
    port: &str,
    res: u32,
    doc: &Project,
) -> Data {
    let opts = EvalOpts {
        world: doc.world.clone(),
        ..EvalOpts::build(res)
    };
    engine
        .evaluate(
            snap,
            &PortRef::new(id, port),
            doc.world.grid_region(res),
            &opts,
            &CancelToken::new(),
        )
        .unwrap_or_else(|e| panic!("{id:?} `{port}`: {e:?}"))
}

#[test]
fn fixture_project_loads_checks_and_evaluates() {
    let path = project_path();
    let built = project();
    if bless_requested() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        built.save(&path).unwrap();
    }
    let loaded = Project::load(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (TERRANE_BLESS=1 writes it)", path.display()));
    let doc = loaded.project;
    assert_eq!(
        doc.graph, built.graph,
        "the file differs from the built project"
    );
    let reg = registry();
    assert!(doc.placeholders(&reg).is_empty(), "unknown node types");
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    let engine = Engine::new(reg.clone(), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let mut checked = 0;
    let mut types = std::collections::BTreeSet::new();
    for (id, n) in &doc.graph.nodes {
        if !n.type_id.starts_with("datamaps.") {
            continue;
        }
        types.insert(n.type_id.clone());
        let spec = reg.spec(&n.type_id).unwrap();
        for o in spec.outputs {
            let d = eval(&engine, &snap, *id, o.id, 128, &doc);
            let fl = d.as_field().unwrap();
            assert!(fl.all_finite(), "{:?} `{}`", n.label, o.id);
            let (lo, hi) = fl.min_max(0).unwrap();
            if fl.kind == FieldKind::Mask || fl.kind == FieldKind::Color {
                assert!(
                    lo >= 0.0 && hi <= 1.0,
                    "{:?} `{}`: {lo}..{hi}",
                    n.label,
                    o.id
                );
            }
            // Not flat garbage: every map varies over this terrain.
            assert!(hi > lo, "{:?} `{}` is constant", n.label, o.id);
            checked += 1;
        }
    }
    // The seven N16 nodes; nodes added later (M2.5 on) have their own fixtures in
    // tests/fixtures/m25 (edit by HR5).
    assert_eq!(types.len(), 7);
    assert!(checked >= 14, "{checked}");
}

/// The harness wires every optional input, so it checks Soil Cover with a wired sediment map and
/// Direction Hue with a wired vector. This test checks the other paths (the soil estimate from
/// the height, the downhill hue of a height) on the fixture terrain: the 3 x 3 tile layout at
/// odd offsets equals the whole request bit for bit (rule 3a of a Halo node).
#[test]
fn height_only_paths_are_tile_invariant() {
    let doc = project();
    let reg = registry();
    let engine = Engine::new(reg, Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let g = doc.world.grid_region(512);
    let [gx, gy] = g.world_px();
    let region = terrane_core::region::Region::on_grid(g.px, gx + 129, gy + 85, 256, 256);
    let tiles = terrane_testkit::cfg::tile_layout(&region);
    let opts = EvalOpts {
        world: doc.world.clone(),
        ..EvalOpts::build(512)
    };
    for label in ["Soil Cover", "Direction Hue", "Curvature", "Slope"] {
        let id = *doc
            .graph
            .nodes
            .iter()
            .find(|(_, n)| n.label.as_deref() == Some(label))
            .unwrap()
            .0;
        let port = if label == "Direction Hue" {
            "color"
        } else {
            "mask"
        };
        let run = |r| {
            engine
                .evaluate(
                    &snap,
                    &PortRef::new(id, port),
                    r,
                    &opts,
                    &CancelToken::new(),
                )
                .unwrap()
                .as_field()
                .unwrap()
                .as_ref()
                .clone()
        };
        let whole = run(region);
        let mut tiled =
            terrane_core::field::Field::with_channels(whole.kind, region, whole.channels);
        for t in &tiles {
            tiled.paste(&run(*t)).unwrap();
        }
        assert!(
            whole.bits_eq(&tiled),
            "{label}: tiles differ from the whole request"
        );
    }
}
