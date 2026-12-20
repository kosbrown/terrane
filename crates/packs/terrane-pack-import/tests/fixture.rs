//! N09: the fixture project `tests/fixtures/m2/N09.terrane` and its source files in
//! `tests/fixtures/m2/N09-files/` (a 16-bit PNG and an 8-bit WebP heightmap, an SVG drawing,
//! a volcano OBJ and the unit pyramid OBJ).
//!
//! The project and the files are built here in code. The heightmaps come from `basic.noise`
//! (a dev-dependency only: packs do not depend on each other at run time). The test loads the
//! committed project, checks that its graph equals the built one and passes `GraphDoc::check`,
//! checks that the files are there, and evaluates every output of every Import node at 128 px.
//!
//! The project stores the file paths relative to the repository root (the engine has no
//! project-relative paths; run `terrane eval` from the repository root). The test rewrites them
//! to absolute paths before it evaluates.
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-import --test fixture` rewrites the project and
//! the files.

#![allow(clippy::unwrap_used)]

use glam::DVec2;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::io::common::quantize_u16;
use terrane_core::io::image_out::{write_png_gray16, write_webp_rgba8};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Transform2D, Transform3D};
use terrane_core::project::format::Project;
use terrane_core::region::DRect;
use terrane_core::registry::Registry;
use terrane_testkit::golden::bless_requested;

/// World size of the fixture: 8,192 m, so a 1024 px render has 8 m pixels.
const WORLD_M: f64 = 8192.0;

/// The folder of the source files, relative to the repository root.
const FILES: &str = "tests/fixtures/m2/N09-files";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn project_path() -> PathBuf {
    root().join("tests/fixtures/m2/N09.terrane")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_import::register(&mut r);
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

fn e(s: &str) -> ParamValue {
    ParamValue::Enum(s.into())
}

fn file(name: &str) -> ParamValue {
    ParamValue::FilePath(format!("{FILES}/{name}"))
}

/// The N09 fixture on an 8,192 m world, heights 0 to 3,000 m:
///
/// - "Heightmap PNG": a 16-bit PNG terrain (384 px) stretched over the world, 0 to 1,200 m;
/// - "Heightmap WebP": the same terrain as an 8-bit WebP (256 px), debanded (Auto);
/// - "Heightmap WebP Terraced": the WebP with deband off (the 8-bit terraces);
/// - "Drawing SVG": an SVG drawing of islands and a ridge, fitted inside, 0 to 600 m;
/// - "Drawing Soft": the drawing through a 60 m Blur (a template-style use);
/// - "Volcano OBJ": a cone with a crater (Z up, z scaled by 0.6), fitted inside, turned by
///   20 degrees;
/// - "Pyramid OBJ": the unit pyramid, 4,000 m wide, turned by 30 degrees, from 200 m up;
/// - "Pyramid Y-up": the same pyramid read with Y up, lying on its side, stretched over the
///   world, 0 to 1,500 m.
pub fn project() -> Project {
    let mut p = Project::new("N09 import nodes");
    p.world.rect = DRect::new(DVec2::ZERO, DVec2::splat(WORLD_M));
    p.world.height_range = (0.0, 3000.0);
    let g = &mut p.graph;
    node(
        g,
        "import.import",
        "Heightmap PNG",
        [0.0, 0.0],
        &[("file", file("heightmap16.png")), ("high", f(1200.0))],
    );
    node(
        g,
        "import.import",
        "Heightmap WebP",
        [0.0, 160.0],
        &[("file", file("heightmap8.webp")), ("high", f(1200.0))],
    );
    node(
        g,
        "import.import",
        "Heightmap WebP Terraced",
        [0.0, 320.0],
        &[
            ("file", file("heightmap8.webp")),
            ("high", f(1200.0)),
            ("deband", e("off")),
        ],
    );
    let drawing = node(
        g,
        "import.import",
        "Drawing SVG",
        [0.0, 480.0],
        &[
            ("file", file("drawing.svg")),
            ("fit", e("contain")),
            ("high", f(600.0)),
        ],
    );
    let soft = node(
        g,
        "basic.blur",
        "Drawing Soft",
        [240.0, 480.0],
        &[("radius", f(60.0))],
    );
    g.connect(Edge {
        from: PortRef::new(drawing, "height"),
        to: PortRef::new(soft, "height"),
        slot: 0,
    })
    .unwrap();
    node(
        g,
        "import.import",
        "Volcano OBJ",
        [0.0, 640.0],
        &[
            ("file", file("volcano.obj")),
            ("fit", e("contain")),
            (
                "mesh_transform",
                ParamValue::Transform3D(Transform3D {
                    scale: [1.0, 1.0, 0.6],
                    ..Transform3D::default()
                }),
            ),
            (
                "transform",
                ParamValue::Transform2D(Transform2D {
                    rotate_deg: 20.0,
                    ..Transform2D::default()
                }),
            ),
        ],
    );
    node(
        g,
        "import.import",
        "Pyramid OBJ",
        [0.0, 800.0],
        &[
            ("file", file("pyramid.obj")),
            ("fit", e("size")),
            ("width", f(4000.0)),
            ("low", f(200.0)),
            (
                "transform",
                ParamValue::Transform2D(Transform2D {
                    rotate_deg: 30.0,
                    ..Transform2D::default()
                }),
            ),
        ],
    );
    node(
        g,
        "import.import",
        "Pyramid Y-up",
        [0.0, 960.0],
        &[
            ("file", file("pyramid.obj")),
            ("up_axis", e("y")),
            ("fit", e("stretch")),
            ("high", f(1500.0)),
        ],
    );
    p
}

// ---------------------------------------------------------------------------------------------
// The source files.

/// The terrain of the heightmaps: ridged noise plus rolling hills, evaluated with basic.noise
/// at `res` px on the fixture world, normalised to 0..1.
fn terrain(res: u32) -> Vec<f32> {
    let mut p = Project::new("terrain");
    p.world.rect = DRect::new(DVec2::ZERO, DVec2::splat(WORLD_M));
    let g = &mut p.graph;
    let ridges = node(
        g,
        "basic.noise",
        "Ridges",
        [0.0, 0.0],
        &[
            ("kind", e("ridged")),
            ("seed", ParamValue::Seed(31)),
            ("period", f(4000.0)),
            ("octaves", ParamValue::Int(6)),
            ("roughness", f(0.45)),
            ("warp", f(400.0)),
            ("amplitude", f(900.0)),
        ],
    );
    let reg = registry();
    let engine = Engine::new(reg, Budget::new(1 << 30));
    let snap = GraphSnapshot::new(p.graph.clone(), 0);
    let opts = EvalOpts {
        world: p.world.clone(),
        ..EvalOpts::build(res)
    };
    let d = engine
        .evaluate(
            &snap,
            &PortRef::new(ridges, "height"),
            p.world.grid_region(res),
            &opts,
            &CancelToken::new(),
        )
        .unwrap();
    let Data::Field(fl) = d else {
        panic!("not a field")
    };
    let (lo, hi) = fl.min_max(0).unwrap();
    // North first, as files are.
    let w = fl.w() as usize;
    let mut out = Vec::with_capacity(fl.data().len());
    for y in (0..fl.h()).rev() {
        out.extend(fl.row(y)[..w].iter().map(|&v| (v - lo) / (hi - lo)));
    }
    out
}

/// A hand-drawn map: a large island (curves), a small round island, a ring atoll and a ridge
/// line. White is high, black is the sea floor.
const DRAWING_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="300" viewBox="0 0 400 300">
  <rect x="0" y="0" width="400" height="300" fill="#000000"/>
  <path d="M 60 150 C 60 70 170 40 220 80 C 270 120 250 200 190 230 C 130 260 60 230 60 150 Z" fill="#7a7a7a"/>
  <path d="M 100 150 C 120 110 170 100 200 130 C 215 150 190 190 150 190 C 115 190 90 170 100 150 Z" fill="#c8c8c8"/>
  <circle cx="320" cy="80" r="35" fill="#9a9a9a"/>
  <circle cx="320" cy="80" r="15" fill="#ffffff"/>
  <circle cx="310" cy="220" r="40" fill="none" stroke="#8c8c8c" stroke-width="12"/>
  <polyline points="120,120 160,145 185,175" fill="none" stroke="#ffffff" stroke-width="6"/>
</svg>
"##;

/// The unit pyramid: base `[-1, 1]^2` at z = 0, apex `(0, 0, 1)`.
const PYRAMID_OBJ: &str = "# unit pyramid: base [-1, 1]^2 at z = 0, apex (0, 0, 1)\n\
v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nv 0 0 1\n\
f 1 2 5\nf 2 3 5\nf 3 4 5\nf 4 1 5\nf 1 4 3\nf 1 3 2\n";

/// A volcano: a cone with a crater and radial gullies, radius 1, Z up.
fn volcano_obj() -> String {
    const RINGS: usize = 32;
    const SEG: usize = 72;
    let profile = |r: f64, a: f64| {
        let rim = 0.2;
        let base = if r < rim {
            0.5 + 0.3 * (r / rim) * (r / rim)
        } else {
            let t = (r - rim) / (1.0 - rim);
            0.8 * fmath::powi64(1.0 - t, 2) + 0.02 * (1.0 - t)
        };
        let (s, _) = fmath::sin_cos64(a * 11.0);
        let (s2, _) = fmath::sin_cos64(a * 5.0 + 1.0);
        base + (0.035 * s + 0.02 * s2) * r * (1.0 - r) * 4.0 * if r < rim { 0.0 } else { 1.0 }
    };
    let mut s = String::from("# volcano: cone with a crater, radius 1, Z up\n");
    writeln!(s, "v 0 0 {:.5}", profile(0.0, 0.0)).unwrap();
    for i in 1..=RINGS {
        let r = i as f64 / RINGS as f64;
        for k in 0..SEG {
            let a = k as f64 / SEG as f64 * std::f64::consts::TAU;
            let (sa, ca) = fmath::sin_cos64(a);
            writeln!(s, "v {:.4} {:.4} {:.4}", r * ca, r * sa, profile(r, a)).unwrap();
        }
    }
    let v = |i: usize, k: usize| 2 + (i - 1) * SEG + k % SEG; // 1-based OBJ index
    for k in 0..SEG {
        writeln!(s, "f 1 {} {}", v(1, k), v(1, k + 1)).unwrap();
    }
    for i in 1..RINGS {
        for k in 0..SEG {
            let (a, b, c, d) = (v(i, k), v(i, k + 1), v(i + 1, k + 1), v(i + 1, k));
            writeln!(s, "f {a} {d} {c}\nf {a} {c} {b}").unwrap();
        }
    }
    s
}

fn write_files(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let n16 = 384u32;
    let t16: Vec<u16> = terrain(n16).into_iter().map(quantize_u16).collect();
    write_png_gray16(
        std::fs::File::create(dir.join("heightmap16.png")).unwrap(),
        n16,
        n16,
        &t16,
    )
    .unwrap();
    let n8 = 256u32;
    let mut rgba = Vec::new();
    for v in terrain(n8) {
        let g = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        rgba.extend_from_slice(&[g, g, g, 255]);
    }
    write_webp_rgba8(
        std::fs::File::create(dir.join("heightmap8.webp")).unwrap(),
        n8,
        n8,
        &rgba,
    )
    .unwrap();
    std::fs::write(dir.join("drawing.svg"), DRAWING_SVG).unwrap();
    std::fs::write(dir.join("pyramid.obj"), PYRAMID_OBJ).unwrap();
    std::fs::write(dir.join("volcano.obj"), volcano_obj()).unwrap();
}

#[test]
fn fixture_project_loads_checks_and_evaluates() {
    let path = project_path();
    let files = root().join(FILES);
    let built = project();
    if bless_requested() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        built.save(&path).unwrap();
        write_files(&files);
    }
    let loaded = Project::load(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (TERRANE_BLESS=1 writes it)", path.display()));
    let mut doc = loaded.project;
    assert_eq!(
        doc.graph, built.graph,
        "the file differs from the built project"
    );
    assert_eq!(doc.world.rect, built.world.rect);
    // The text files are exactly what this test writes.
    assert_eq!(
        std::fs::read_to_string(files.join("drawing.svg")).unwrap(),
        DRAWING_SVG
    );
    assert_eq!(
        std::fs::read_to_string(files.join("pyramid.obj")).unwrap(),
        PYRAMID_OBJ
    );
    assert_eq!(
        std::fs::read_to_string(files.join("volcano.obj")).unwrap(),
        volcano_obj()
    );
    let reg = registry();
    assert!(doc.placeholders(&reg).is_empty(), "unknown node types");
    let issues = doc.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    // Absolute paths for the evaluation (the test runs in the crate folder).
    for n in doc.graph.nodes.values_mut() {
        if let Ok(rel) = n.params.file_path("file").map(str::to_string) {
            n.params.set(
                "file",
                ParamValue::FilePath(root().join(rel).to_string_lossy().into()),
            );
        }
    }
    let engine = Engine::new(reg.clone(), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = EvalOpts {
        world: doc.world.clone(),
        ..EvalOpts::build(128)
    };
    let mut checked = 0;
    for (id, n) in &doc.graph.nodes {
        let spec = reg.spec(&n.type_id).unwrap();
        for o in spec.outputs {
            let d = engine
                .evaluate(
                    &snap,
                    &PortRef::new(*id, o.id),
                    doc.world.grid_region(128),
                    &opts,
                    &CancelToken::new(),
                )
                .unwrap_or_else(|e| panic!("{:?} `{}`: {e:?}", n.label, o.id));
            if let Data::Field(fl) = &d {
                assert!(fl.all_finite(), "{:?} `{}`", n.label, o.id);
                if o.id == "height" {
                    let (lo, hi) = fl.min_max(0).unwrap();
                    assert!(hi - lo > 100.0, "{:?} is flat: {lo}..{hi}", n.label);
                }
                checked += 1;
            }
        }
    }
    // 7 Imports x 3 outputs + the Blur.
    assert_eq!(checked, 22, "{checked}");
}
