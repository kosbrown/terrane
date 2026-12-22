//! N03: the fixture project `tests/fixtures/m2/N03.terrane` (every path node in one graph) and
//! the goldens of its height and mask outputs (128 x 128 on the default world; field golden
//! with tolerance 1e-5 of the range, and a hillshade PNG for heights).
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! equals the built one and passes `GraphDoc::check`, evaluates every output of every node, and
//! compares the fields with `tests/golden/<node label>/<output>.tgf`.
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-path --test fixture` rewrites the project and the
//! goldens.
//!
//! The landscape: Contour Lines (a mountain of irregular smooth rings with elevations and a
//! summit knot, plus a smaller hill whose rings rise by the Interval) -> Contour Surface; Ridge
//! Sweep adds a winding ridge (knot widths and strengths vary); River Channel cuts a tapered
//! channel; Lake Flatten levels a lake 15 m below its shore mean; Terrace Flatten makes a sloping
//! terrace from knot elevations. Road Line -> Road Resample -> Road Edges (both sides) feeds Road
//! Distance; Lake Mask is the lake as a mask.
//!
//! HR11 (M2.5) adds a second project, `tests/fixtures/m25/HR11.terrane`: a river made to
//! meander and a road made rough (Path Roughen) and swept into a hill (goldens
//! `rough_river_channel/*` and `rough_road/*`).

#![allow(clippy::unwrap_used)]

use glam::DVec2;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::FieldKind;
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::ops::fmath;
use terrane_core::params::ParamValue;
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_pack_path::roughen::self_crosses;
use terrane_testkit::golden::{Golden, bless_requested};
use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};

const GOLDEN_RES: u32 = 128;
const GOLDEN_TOL: f32 = 1e-5;

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N03.terrane")
}

fn hr11_project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m25/HR11.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_path::register(&mut r);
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

/// Smooth handles through the knots (Catmull-Rom tangents / 6), rounded to centimetres so the
/// JSON stays short.
fn smooth(mut c: PathCurve) -> PathCurve {
    let n = c.knots.len();
    let pos: Vec<DVec2> = c.knots.iter().map(|k| k.pos).collect();
    for i in 0..n {
        let prev = if i > 0 {
            pos[i - 1]
        } else if c.closed {
            pos[n - 1]
        } else {
            pos[i]
        };
        let next = if i + 1 < n {
            pos[i + 1]
        } else if c.closed {
            pos[0]
        } else {
            pos[i]
        };
        let t = ((next - prev) / 6.0 * 100.0).round() / 100.0;
        c.knots[i].handle_out = t;
        c.knots[i].handle_in = -t;
    }
    c.kind = CurveKind::Bezier;
    c
}

/// An irregular ring of `n` knots around `c` with mean radius `rad`.
fn ring(c: DVec2, rad: f64, phase: f64, n: usize, elevation: Option<f32>) -> PathCurve {
    let knots = (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            let wobble = 1.0
                + 0.16 * fmath::sin64(3.0 * a + phase)
                + 0.08 * fmath::sin64(5.0 * a + 2.0 * phase);
            let (s, co) = fmath::sin_cos64(a);
            let p = c + DVec2::new(co * 1.25, s) * rad * wobble;
            let mut k = Knot::at((p * 100.0).round() / 100.0);
            k.elevation = elevation;
            k
        })
        .collect();
    smooth(PathCurve {
        knots,
        closed: true,
        kind: CurveKind::Bezier,
    })
}

fn open(pts: &[(f64, f64)]) -> PathCurve {
    smooth(PathCurve {
        knots: pts
            .iter()
            .map(|&(x, y)| Knot::at(DVec2::new(x, y)))
            .collect(),
        closed: false,
        kind: CurveKind::Bezier,
    })
}

fn paths(curves: Vec<PathCurve>) -> ParamValue {
    ParamValue::Paths(PathSet { paths: curves })
}

/// The N03 fixture project.
pub fn project() -> Project {
    let mut p = Project::new("N03 path nodes");
    let g = &mut p.graph;

    // a mountain: rings from 150 m (outer) to 1650 m, summit knot at 1900 m
    let peak = DVec2::new(6500.0, 9500.0);
    let mut contours: Vec<PathCurve> = (0..7)
        .map(|k| {
            let rad = 5200.0 - 700.0 * k as f64;
            ring(
                peak,
                rad,
                0.12 * k as f64,
                14,
                Some(150.0 + 250.0 * k as f32),
            )
        })
        .collect();
    let mut top = Knot::at(peak + DVec2::new(150.0, -100.0));
    top.elevation = Some(1900.0);
    contours.push(PathCurve {
        knots: vec![top],
        closed: false,
        kind: CurveKind::Polyline,
    });
    // a smaller hill without knot elevations: Base level + Interval x curve number
    let hill = DVec2::new(12800.0, 3800.0);
    for k in 0..3 {
        contours.push(ring(
            hill,
            1900.0 - 600.0 * k as f64,
            1.0 + 0.15 * k as f64,
            10,
            None,
        ));
    }
    let lines = node(
        g,
        "path.path",
        "Contour Lines",
        [0.0, 0.0],
        &[("paths", paths(contours))],
    );
    let surface = node(
        g,
        "path.contour_surface",
        "Contour Surface",
        [260.0, 0.0],
        &[("base_level", f(250.0)), ("interval", f(220.0))],
    );
    wire(g, lines, "path", surface, "contours");

    // a winding ridge whose width and height change along it
    let mut ridge = open(&[
        (1500.0, 1800.0),
        (4200.0, 3600.0),
        (7600.0, 2600.0),
        (10400.0, 6400.0),
        (14800.0, 8200.0),
    ]);
    for (k, (w, s)) in
        ridge
            .knots
            .iter_mut()
            .zip([(0.6, 0.4), (1.0, 1.0), (1.4, 1.3), (1.0, 0.9), (0.7, 0.5)])
    {
        k.width = w;
        k.strength = s;
    }
    let ridge_line = node(
        g,
        "path.path",
        "Ridge Line",
        [0.0, 160.0],
        &[("paths", paths(vec![ridge]))],
    );
    let ridge_sweep = node(
        g,
        "path.profile_sweep",
        "Ridge Sweep",
        [520.0, 0.0],
        &[
            ("shape", e("ridge")),
            ("width", f(900.0)),
            ("height", f(450.0)),
            ("caps", e("taper")),
            ("taper", f(2500.0)),
            ("mode", e("add")),
        ],
    );
    wire(g, surface, "height", ridge_sweep, "base");
    wire(g, ridge_line, "path", ridge_sweep, "path");

    // a river channel down the valley north of the mountain
    let river_line = node(
        g,
        "path.path",
        "River Line",
        [0.0, 320.0],
        &[(
            "paths",
            paths(vec![open(&[
                (1200.0, 15200.0),
                (4500.0, 14800.0),
                (7600.0, 15600.0),
                (10800.0, 14300.0),
                (13200.0, 12200.0),
                (15600.0, 11600.0),
            ])]),
        )],
    );
    let channel = node(
        g,
        "path.profile_sweep",
        "River Channel",
        [780.0, 0.0],
        &[
            ("shape", e("round")),
            ("width", f(220.0)),
            ("height", f(-45.0)),
            ("caps", e("taper")),
            ("taper", f(1500.0)),
            ("mode", e("add")),
        ],
    );
    wire(g, ridge_sweep, "height", channel, "base");
    wire(g, river_line, "path", channel, "path");

    // a lake on the mountain's eastern flank, 15 m below the mean height of its shore
    let lake = ring(DVec2::new(11200.0, 11000.0), 950.0, 2.5, 9, None);
    let shore = node(
        g,
        "path.path",
        "Lake Shore",
        [0.0, 480.0],
        &[("paths", paths(vec![lake]))],
    );
    let lake_flat = node(
        g,
        "path.flatten_area",
        "Lake Flatten",
        [1040.0, 0.0],
        &[
            ("level_from", e("boundary_mean")),
            ("offset", f(-15.0)),
            ("feather", f(120.0)),
            ("bank", f(25.0)),
            ("reach", f(900.0)),
        ],
    );
    wire(g, channel, "height", lake_flat, "height");
    wire(g, shore, "path", lake_flat, "area");

    // a sloping terrace on the south-west flank from knot elevations
    let mut terrace = PathCurve {
        knots: [
            (2300.0, 6200.0, 520.0),
            (4300.0, 5600.0, 560.0),
            (4700.0, 7300.0, 640.0),
            (2700.0, 7800.0, 600.0),
        ]
        .iter()
        .map(|&(x, y, z)| {
            let mut k = Knot::at(DVec2::new(x, y));
            k.elevation = Some(z);
            k
        })
        .collect(),
        closed: true,
        kind: CurveKind::Polyline,
    };
    terrace.knots[1].corner = true;
    let terrace_area = node(
        g,
        "path.path",
        "Terrace Area",
        [0.0, 640.0],
        &[("paths", paths(vec![terrace]))],
    );
    let terrace_flat = node(
        g,
        "path.flatten_area",
        "Terrace Flatten",
        [1300.0, 0.0],
        &[
            ("level_from", e("per_knot")),
            ("feather", f(60.0)),
            ("bank", f(40.0)),
            ("reach", f(700.0)),
        ],
    );
    wire(g, lake_flat, "height", terrace_flat, "height");
    wire(g, terrace_area, "path", terrace_flat, "area");

    // a road: resampled, edges on both sides, distance to the edges
    let road = node(
        g,
        "path.path",
        "Road Line",
        [0.0, 800.0],
        &[(
            "paths",
            paths(vec![open(&[
                (800.0, 11800.0),
                (3600.0, 12600.0),
                (6200.0, 15900.0),
            ])]),
        )],
    );
    let resample = node(
        g,
        "path.path_resample",
        "Road Resample",
        [260.0, 800.0],
        &[("spacing", f(150.0))],
    );
    wire(g, road, "path", resample, "path");
    let edges = node(
        g,
        "path.path_offset",
        "Road Edges",
        [520.0, 800.0],
        &[("distance", f(40.0)), ("sides", e("both"))],
    );
    wire(g, resample, "path", edges, "path");
    let dist = node(
        g,
        "path.distance_field",
        "Road Distance",
        [780.0, 800.0],
        &[("max_distance", f(600.0))],
    );
    wire(g, edges, "path", dist, "path");
    let mask = node(
        g,
        "path.region_mask",
        "Lake Mask",
        [260.0, 480.0],
        &[("feather", f(150.0)), ("grow", f(40.0))],
    );
    wire(g, shore, "path", mask, "path");
    p
}

fn golden_dir(label: &str) -> String {
    label.to_ascii_lowercase().replace(' ', "_")
}

/// Saves (bless) or loads the project at `path`, checks it equals `built`, evaluates every
/// output of every node and compares the fields with the goldens. Returns the node types, the
/// number of field outputs and of path sets.
fn check_project(
    path: &Path,
    built: &Project,
) -> (std::collections::BTreeSet<String>, usize, usize) {
    if bless_requested() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        built.save(path).unwrap();
    }
    let loaded = Project::load(path).unwrap_or_else(|e| {
        panic!(
            "{}: {e} (TERRANE_BLESS=1 writes the fixture project)",
            path.display()
        )
    });
    let doc = loaded.project;
    assert_eq!(
        doc.graph, built.graph,
        "the file differs from the built project"
    );
    let reg = registry();
    assert!(doc.placeholders(&reg).is_empty(), "unknown node types");
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    let types: std::collections::BTreeSet<String> = doc
        .graph
        .nodes
        .values()
        .map(|n| n.type_id.clone())
        .collect();

    let engine = Engine::new(reg.clone(), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = EvalOpts {
        world: doc.world.clone(),
        ..EvalOpts::build(GOLDEN_RES)
    };
    let region = doc.world.grid_region(GOLDEN_RES);
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    let (mut fields, mut path_sets, mut goldens) = (0, 0, 0);
    for (id, n) in &doc.graph.nodes {
        let spec = reg.spec(&n.type_id).unwrap();
        let label = n.label.clone().unwrap_or_default();
        for o in spec.outputs {
            let d = engine
                .evaluate(
                    &snap,
                    &PortRef::new(*id, o.id),
                    region,
                    &opts,
                    &CancelToken::new(),
                )
                .unwrap_or_else(|e| panic!("{label} `{}`: {e:?}", o.id));
            match &d {
                Data::Paths(ps) => {
                    assert!(!ps.is_empty(), "{label}");
                    for c in &ps.paths {
                        let pts: Vec<DVec2> = c.knots.iter().map(|k| k.pos).collect();
                        if n.type_id == "path.path_roughen" {
                            assert!(!self_crosses(&pts, c.closed), "{label} crosses itself");
                        }
                    }
                    path_sets += 1;
                }
                Data::Field(fl) => {
                    assert!(fl.all_finite(), "{label} `{}`", o.id);
                    fields += 1;
                    let uniform = fl.min_max(0).is_some_and(|(lo, hi)| lo == hi);
                    assert!(!uniform, "{label} `{}` is uniform", o.id);
                    let name = format!("{}/{}", golden_dir(&label), o.id);
                    golden
                        .check_field(&name, fl, GOLDEN_TOL)
                        .unwrap_or_else(|e| panic!("{e}"));
                    goldens += 1;
                    if fl.kind == FieldKind::Height {
                        let hs = hillshade(fl, ShadeOpts::default());
                        let png = encode_png(fl.region.w, fl.region.h, 1, &hs).unwrap();
                        golden
                            .check_bytes(&format!("{name}.hillshade.png"), &png)
                            .unwrap_or_else(|e| panic!("{e}"));
                    }
                }
                other => panic!("{label} `{}`: unexpected {other:?}", o.id),
            }
        }
    }
    println!("{fields} field outputs, {path_sets} path sets, {goldens} field goldens");
    (types, fields, path_sets)
}

#[test]
fn fixture_project_loads_checks_evaluates_and_matches_goldens() {
    let (types, fields, path_sets) = check_project(&project_path(), &project());
    // every node of M2 (Path Roughen, M2.5, is in the HR11 project)
    assert_eq!(types.len(), terrane_pack_path::NODE_COUNT - 1, "{types:?}");
    assert!(!types.contains("path.path_roughen"));
    assert_eq!(path_sets, 8);
    assert_eq!(fields, 12);
}

/// HR11: a long river line across the default world, a winding road, and a hill to cut them
/// into.
pub fn hr11_project() -> Project {
    let mut p = Project::new("HR11 Path Roughen");
    let g = &mut p.graph;
    // a broad hill from three rings
    let hill = DVec2::new(8600.0, 8000.0);
    let rings: Vec<PathCurve> = (0..3)
        .map(|k| {
            ring(
                hill,
                6200.0 - 2000.0 * k as f64,
                0.4 * k as f64,
                12,
                Some(100.0 + 300.0 * k as f32),
            )
        })
        .collect();
    let hill_lines = node(
        g,
        "path.path",
        "Hill Contours",
        [0.0, 0.0],
        &[("paths", paths(rings))],
    );
    let surface = node(
        g,
        "path.contour_surface",
        "Hill Surface",
        [260.0, 0.0],
        &[("base_level", f(0.0)), ("interval", f(300.0))],
    );
    wire(g, hill_lines, "path", surface, "contours");

    // a river along the hill's southern foot, made to meander
    let river = node(
        g,
        "path.path",
        "River Line",
        [0.0, 160.0],
        &[(
            "paths",
            paths(vec![open(&[
                (600.0, 3000.0),
                (4800.0, 2200.0),
                (9000.0, 3400.0),
                (12800.0, 2000.0),
                (15800.0, 3600.0),
            ])]),
        )],
    );
    let meander = node(
        g,
        "path.path_roughen",
        "River Meander",
        [260.0, 160.0],
        &[
            ("mode", e("meander")),
            ("wavelength", f(2000.0)),
            ("amplitude", f(330.0)),
            ("variation", f(0.6)),
            ("seed", ParamValue::Seed(11)),
        ],
    );
    wire(g, river, "path", meander, "path");
    let channel = node(
        g,
        "path.profile_sweep",
        "Rough River Channel",
        [520.0, 0.0],
        &[
            ("shape", e("round")),
            ("width", f(240.0)),
            ("height", f(-40.0)),
            ("caps", e("taper")),
            ("taper", f(1200.0)),
            ("mode", e("add")),
        ],
    );
    wire(g, surface, "height", channel, "base");
    wire(g, meander, "path", channel, "path");

    // a road over the hill, made rough
    let road = node(
        g,
        "path.path",
        "Road Line",
        [0.0, 320.0],
        &[(
            "paths",
            paths(vec![open(&[
                (2000.0, 14600.0),
                (5600.0, 11000.0),
                (8400.0, 9800.0),
                (11600.0, 11400.0),
                (14400.0, 14800.0),
            ])]),
        )],
    );
    let rough = node(
        g,
        "path.path_roughen",
        "Road Roughen",
        [260.0, 320.0],
        &[
            ("mode", e("fractal")),
            ("roughness", f(0.45)),
            ("levels", ParamValue::Int(6)),
            ("spacing", f(900.0)),
            ("seed", ParamValue::Seed(5)),
        ],
    );
    wire(g, road, "path", rough, "path");
    let road_sweep = node(
        g,
        "path.profile_sweep",
        "Rough Road",
        [780.0, 0.0],
        &[
            ("shape", e("flat_top")),
            ("width", f(90.0)),
            ("height", f(8.0)),
            ("caps", e("round")),
            ("mode", e("add")),
        ],
    );
    wire(g, channel, "height", road_sweep, "base");
    wire(g, rough, "path", road_sweep, "path");
    p
}

#[test]
fn hr11_project_loads_checks_evaluates_and_matches_goldens() {
    let (types, fields, path_sets) = check_project(&hr11_project_path(), &hr11_project());
    assert!(types.contains("path.path_roughen"));
    // Hill Contours, River Line, River Meander, Road Line, Road Roughen
    assert_eq!(path_sets, 5);
    // Hill Surface height, two sweeps x (height, mask)
    assert_eq!(fields, 5);
}
