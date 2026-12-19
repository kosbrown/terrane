//! N05: the fixture project `tests/fixtures/m2/N05.terrane` (both paint nodes, four paint
//! layers in `N05.assets`) and the goldens of its outputs (128 x 128 on the default world; field
//! golden with tolerance 1e-5 of the range, and a hillshade PNG for heights), plus one golden per
//! stroke op for each node.
//!
//! The project is built here in code. The test loads the committed file, checks that its graph
//! and its paint layers equal the built ones and that it passes `GraphDoc::check`, evaluates
//! every output of every node, and compares the fields with `tests/golden/<node label>/<output>`.
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-paint --test fixture` rewrites the project and
//! the goldens.
//!
//! The landscape: Sketched Range draws a mountain range with Ridge strokes (a main spine, two
//! spurs, a peak) and two Raise hills on a 300 m base, Sharp profile, naturalized. Sketched
//! Valley takes it as input, carves a winding river valley, flattens one hill into a mesa,
//! levels a lake basin and erases a piece of a spur, Smooth profile, lightly naturalized. Forest
//! Mask paints feathered forest bands along the valley; Snow Mask paints the high ridges,
//! flattened at 1024 px, with one stroke painted after the flatten.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::ctx::MemBackend;
use terrane_core::data::{Data, ResourceId};
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::paint::{PaintLayer, PaintOp, Stroke};
use terrane_core::params::{ParamValue, Params};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_pack_paint::{paint_mask, sketch_height};
use terrane_testkit::golden::{Golden, bless_requested};
use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};

const GOLDEN_RES: u32 = 128;
const GOLDEN_TOL: f32 = 1e-5;

fn project_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N05.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_paint::register(&mut r);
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

fn f(v: f64) -> ParamValue {
    ParamValue::Float(v)
}

fn e(v: &str) -> ParamValue {
    ParamValue::Enum(v.into())
}

/// A hand-drawn-looking stroke path: Catmull-Rom through `pts`, sampled every `step` metres,
/// with a small sideways wobble, rounded to centimetres (as the Paint tool records a drag).
fn drawn(pts: &[[f64; 2]], step: f64, wobble: f64, phase: f64) -> Vec<[f64; 2]> {
    if pts.len() < 2 {
        return pts.to_vec();
    }
    let n = pts.len();
    let at = |i: isize| pts[i.clamp(0, n as isize - 1) as usize];
    let mut out = Vec::new();
    let mut walked = 0.0;
    for i in 0..n - 1 {
        let (p0, p1, p2, p3) = (
            at(i as isize - 1),
            at(i as isize),
            at(i as isize + 1),
            at(i as isize + 2),
        );
        let (ex, ey) = (p2[0] - p1[0], p2[1] - p1[1]);
        let len = (ex * ex + ey * ey).sqrt();
        let k = (len / step).ceil().max(1.0) as usize;
        for j in 0..k {
            let t = j as f64 / k as f64;
            let (t2, t3) = (t * t, t * t * t);
            let c = |a: f64, b: f64, c: f64, d: f64| {
                0.5 * (2.0 * b
                    + (-a + c) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
                    + (-a + 3.0 * b - 3.0 * c + d) * t3)
            };
            let x = c(p0[0], p1[0], p2[0], p3[0]);
            let y = c(p0[1], p1[1], p2[1], p3[1]);
            let (dx, dy) = (p2[0] - p1[0], p2[1] - p1[1]);
            let w = wobble * fmath::sin64(walked / 700.0 + phase)
                + 0.4 * wobble * fmath::sin64(walked / 230.0 + 2.0 * phase);
            let (nx, ny) = (-dy / len.max(1e-9), dx / len.max(1e-9));
            out.push([
                ((x + nx * w) * 100.0).round() / 100.0,
                ((y + ny * w) * 100.0).round() / 100.0,
            ]);
            walked += len / k as f64;
        }
    }
    out.push(pts[n - 1]);
    out
}

fn stroke(op: PaintOp, pts: Vec<[f64; 2]>, radius: f64, hardness: f32, value: f32) -> Stroke {
    Stroke::new(op, pts, radius).hardness(hardness).value(value)
}

/// Sketched Range: Ridge (MaxWith) spine, spurs and a peak, two Raise (Add) hills.
fn range_layer() -> PaintLayer {
    let mut l = PaintLayer::new();
    let spine = drawn(
        &[
            [2200.0, 2600.0],
            [4800.0, 6200.0],
            [7400.0, 8100.0],
            [10400.0, 9900.0],
            [12400.0, 12300.0],
            [13900.0, 14600.0],
        ],
        120.0,
        180.0,
        0.3,
    );
    for st in [
        stroke(
            PaintOp::Add,
            drawn(&[[3600.0, 12600.0]], 1.0, 0.0, 0.0),
            2300.0,
            0.15,
            420.0,
        ),
        stroke(
            PaintOp::Add,
            drawn(&[[13200.0, 3400.0], [14200.0, 4600.0]], 120.0, 120.0, 1.0),
            2100.0,
            0.1,
            560.0,
        ),
        stroke(PaintOp::MaxWith, spine, 3000.0, 0.0, 1700.0),
        stroke(
            PaintOp::MaxWith,
            drawn(
                &[[7400.0, 8100.0], [6600.0, 9900.0], [5600.0, 11600.0]],
                120.0,
                150.0,
                2.0,
            ),
            1900.0,
            0.0,
            1300.0,
        ),
        stroke(
            PaintOp::MaxWith,
            drawn(
                &[[10400.0, 9900.0], [11800.0, 8200.0], [12700.0, 6300.0]],
                120.0,
                150.0,
                4.0,
            ),
            1700.0,
            0.0,
            1200.0,
        ),
        stroke(
            PaintOp::MaxWith,
            vec![[10350.0, 9950.0]],
            1500.0,
            0.0,
            2350.0,
        ),
    ] {
        l.push(st).unwrap();
    }
    l
}

/// Sketched Valley: Carve (Subtract) a river valley, Flatten a mesa and a lake basin, Erase a
/// piece of a spur.
fn valley_layer() -> PaintLayer {
    let mut l = PaintLayer::new();
    let river = drawn(
        &[
            [0.0, 8600.0],
            [2600.0, 8300.0],
            [4300.0, 7000.0],
            [6100.0, 4700.0],
            [8600.0, 3300.0],
            [11400.0, 2500.0],
            [16384.0, 1900.0],
        ],
        100.0,
        220.0,
        5.0,
    );
    for st in [
        stroke(PaintOp::Subtract, river, 1100.0, 0.1, 230.0),
        stroke(
            PaintOp::FlattenTo,
            vec![[3600.0, 12600.0]],
            1700.0,
            0.55,
            560.0,
        ),
        stroke(
            PaintOp::FlattenTo,
            drawn(&[[8600.0, 11800.0], [9700.0, 12500.0]], 100.0, 80.0, 0.5),
            800.0,
            0.5,
            1000.0,
        ),
        stroke(
            PaintOp::MinWith,
            vec![[12600.0, 2100.0]],
            1200.0,
            0.4,
            120.0,
        ),
        stroke(
            PaintOp::Erase,
            drawn(&[[12300.0, 7000.0], [12800.0, 5800.0]], 100.0, 60.0, 0.1),
            650.0,
            0.3,
            0.0,
        ),
    ] {
        l.push(st).unwrap();
    }
    l
}

/// Forest Mask: bands along the valley sides, one Erase gap.
fn forest_layer() -> PaintLayer {
    let mut l = PaintLayer::new();
    for (k, pts) in [
        vec![
            [800.0, 10000.0],
            [3000.0, 9600.0],
            [5200.0, 8400.0],
            [7000.0, 6000.0],
        ],
        vec![
            [2000.0, 6400.0],
            [4200.0, 5000.0],
            [6800.0, 2600.0],
            [9800.0, 1500.0],
        ],
        vec![[9500.0, 4800.0], [12000.0, 4000.0], [15800.0, 3700.0]],
    ]
    .into_iter()
    .enumerate()
    {
        l.push(
            stroke(
                PaintOp::Paint,
                drawn(&pts, 100.0, 250.0, k as f64),
                750.0,
                0.4,
                1.0,
            )
            .opacity(0.9),
        )
        .unwrap();
    }
    l.push(stroke(
        PaintOp::Erase,
        vec![[4300.0, 5600.0]],
        600.0,
        0.3,
        0.0,
    ))
    .unwrap();
    l
}

/// Snow Mask: the high ridges, flattened at 1024 px (16 m), then one more stroke.
fn snow_layer() -> PaintLayer {
    let mut l = PaintLayer::new();
    l.push(stroke(
        PaintOp::Paint,
        drawn(
            &[
                [4800.0, 6200.0],
                [7400.0, 8100.0],
                [10400.0, 9900.0],
                [12400.0, 12300.0],
            ],
            100.0,
            200.0,
            1.5,
        ),
        900.0,
        0.2,
        1.0,
    ))
    .unwrap();
    l.push(stroke(
        PaintOp::Paint,
        vec![[10350.0, 9950.0]],
        1300.0,
        0.3,
        1.0,
    ))
    .unwrap();
    l.flatten(WorldInfo::default().px_for_res(1024)).unwrap();
    l.push(stroke(
        PaintOp::Subtract,
        vec![[8900.0, 9000.0]],
        700.0,
        0.2,
        0.6,
    ))
    .unwrap();
    l
}

pub fn project() -> Project {
    let mut p = Project::new("N05 paint nodes");
    let range = p
        .resources
        .insert("Range strokes", range_layer().to_resource().unwrap())
        .unwrap();
    let valley = p
        .resources
        .insert("Valley strokes", valley_layer().to_resource().unwrap())
        .unwrap();
    let forest = p
        .resources
        .insert("Forest strokes", forest_layer().to_resource().unwrap())
        .unwrap();
    let snow = p
        .resources
        .insert("Snow strokes", snow_layer().to_resource().unwrap())
        .unwrap();
    let g = &mut p.graph;
    let a = node(
        g,
        "paint.sketch_height",
        "Sketched Range",
        [0.0, 0.0],
        &[
            ("strokes", ParamValue::Paint(Some(range))),
            ("base", f(300.0)),
            ("profile", e("sharp")),
            ("naturalize", f(0.5)),
            ("detail_size", f(2000.0)),
            ("seed", ParamValue::Seed(11)),
        ],
    );
    let b = node(
        g,
        "paint.sketch_height",
        "Sketched Valley",
        [260.0, 0.0],
        &[
            ("strokes", ParamValue::Paint(Some(valley))),
            ("profile", e("smooth")),
            ("naturalize", f(0.35)),
            ("detail_size", f(700.0)),
            ("seed", ParamValue::Seed(5)),
        ],
    );
    g.connect(Edge {
        from: PortRef::new(a, "height"),
        to: PortRef::new(b, "height"),
        slot: 0,
    })
    .unwrap();
    node(
        g,
        "paint.paint_mask",
        "Forest Mask",
        [0.0, 200.0],
        &[
            ("strokes", ParamValue::Paint(Some(forest))),
            ("feather", f(300.0)),
        ],
    );
    node(
        g,
        "paint.paint_mask",
        "Snow Mask",
        [260.0, 200.0],
        &[
            ("strokes", ParamValue::Paint(Some(snow))),
            ("bake_res", e("1024")),
        ],
    );
    p
}

fn golden_dir(label: &str) -> String {
    label.to_ascii_lowercase().replace(' ', "_")
}

fn check_height_png(golden: &Golden, name: &str, fl: &Field) {
    let hs = hillshade(fl, ShadeOpts::default());
    let png = encode_png(fl.region.w, fl.region.h, 1, &hs).unwrap();
    golden
        .check_bytes(&format!("{name}.hillshade.png"), &png)
        .unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn fixture_project_loads_checks_evaluates_and_matches_goldens() {
    let path = project_path();
    let built = project();
    if bless_requested() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        built.save(&path).unwrap();
    }
    let loaded = Project::load(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e} (TERRANE_BLESS=1 writes the fixture project)",
            path.display()
        )
    });
    assert!(
        loaded.report.resource_problems.is_empty(),
        "{:?}",
        loaded.report.resource_problems
    );
    let doc = loaded.project;
    assert_eq!(
        doc.graph, built.graph,
        "the file differs from the built project"
    );
    for id in built.resources.ids() {
        let a = built.resources.paint(id).unwrap();
        let b = doc.resources.paint(id).unwrap();
        assert_eq!(a, b, "paint layer {id:?}");
    }
    let reg = registry();
    assert!(doc.placeholders(&reg).is_empty(), "unknown node types");
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");

    let engine = Engine::new(reg.clone(), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = EvalOpts {
        world: doc.world.clone(),
        resources: doc.resource_table(),
        ..EvalOpts::build(GOLDEN_RES)
    };
    let region = doc.world.grid_region(GOLDEN_RES);
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    let mut fields = 0;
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
            let Data::Field(fl) = &d else {
                panic!("{label} `{}`: unexpected {d:?}", o.id);
            };
            assert!(fl.all_finite(), "{label} `{}`", o.id);
            let uniform = fl.min_max(0).is_some_and(|(lo, hi)| lo == hi);
            assert!(!uniform, "{label} `{}` is uniform", o.id);
            let name = format!("{}/{}", golden_dir(&label), o.id);
            golden
                .check_field(&name, fl, GOLDEN_TOL)
                .unwrap_or_else(|e| panic!("{e}"));
            if fl.kind == FieldKind::Height {
                check_height_png(&golden, &name, fl);
            }
            fields += 1;
        }
    }
    assert_eq!(fields, 4);
}

fn op_name(op: PaintOp) -> &'static str {
    match op {
        PaintOp::Paint => "paint",
        PaintOp::Erase => "erase",
        PaintOp::Add => "add",
        PaintOp::Subtract => "subtract",
        PaintOp::MaxWith => "max_with",
        PaintOp::MinWith => "min_with",
        PaintOp::FlattenTo => "flatten_to",
    }
}

fn run(node: &dyn Node, layer: &PaintLayer, set: &[(&str, ParamValue)], out: &str) -> Field {
    let spec = node.spec();
    let mut params = Params::defaults(spec.params);
    params.set("strokes", ParamValue::Paint(Some(ResourceId(1))));
    for (k, v) in set {
        params.set(*k, v.clone());
    }
    let r = WorldInfo::default().grid_region(GOLDEN_RES);
    let mut b = MemBackend::new(spec, r)
        .with_params(&params)
        .unwrap()
        .resource(ResourceId(1), layer.to_resource().unwrap());
    b.run(node).unwrap();
    (**b.output_field(out).unwrap()).clone()
}

/// Definition of done: goldens per stroke op. Each layer has a wide first stroke and then one
/// stroke of the op across it, so the op's blend with both the background and painted ground
/// shows.
#[test]
fn goldens_per_stroke_op() {
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    let across = drawn(
        &[[2000.0, 3000.0], [7000.0, 9000.0], [14000.0, 12000.0]],
        150.0,
        150.0,
        0.7,
    );
    for op in PaintOp::ALL {
        // Mask: a 0.6 disc, then the op (value 0.5 / 0.9).
        let mut m = PaintLayer::new();
        m.push(stroke(
            PaintOp::Paint,
            vec![[8000.0, 8000.0]],
            4000.0,
            0.3,
            0.6,
        ))
        .unwrap();
        let v = if matches!(op, PaintOp::MaxWith | PaintOp::Paint) {
            0.9
        } else {
            0.5
        };
        m.push(stroke(op, across.clone(), 1200.0, 0.4, v)).unwrap();
        let mask = run(&paint_mask::PaintMask, &m, &[], "mask");
        golden
            .check_field(&format!("ops/mask_{}", op_name(op)), &mask, GOLDEN_TOL)
            .unwrap_or_else(|e| panic!("{e}"));
        // Height: a 600 m hill on 200 m, then the op (value 900 m / 250 m).
        let mut h = PaintLayer::new();
        h.push(stroke(
            PaintOp::Add,
            vec![[8000.0, 8000.0]],
            4500.0,
            0.0,
            600.0,
        ))
        .unwrap();
        let v = match op {
            PaintOp::MaxWith | PaintOp::Paint | PaintOp::FlattenTo => 900.0,
            _ => 250.0,
        };
        h.push(stroke(op, across.clone(), 1200.0, 0.2, v)).unwrap();
        let height = run(
            &sketch_height::SketchHeight,
            &h,
            &[("base", f(200.0))],
            "height",
        );
        let name = format!("ops/height_{}", op_name(op));
        golden
            .check_field(&name, &height, GOLDEN_TOL)
            .unwrap_or_else(|e| panic!("{e}"));
        check_height_png(&golden, &name, &height);
        // Every op changes something on both layers.
        assert!(height.min_max(0).is_some_and(|(lo, hi)| hi > lo));
    }
}
