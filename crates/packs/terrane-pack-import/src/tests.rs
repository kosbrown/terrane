//! Pack tests: registration and docs, the conformance harness (with no file and with a real
//! PNG, WebP, SVG and OBJ file), and the cases of the definition of done (plan.json N09).

#![allow(clippy::unwrap_used)]

use crate::import::{Import, SPEC, STRETCHED_NOTICE, eval_file, svg_paths};
use crate::register;
use glam::DVec2;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, MemBackend, ViewInfo};
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::io::common::{Norm, quantize_u16};
use terrane_core::io::image_out::{
    u16_from_field, write_png_gray8, write_png_gray16, write_webp_rgba8,
};
use terrane_core::node::{ActionResult, ConformanceCfg, Node};
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params, Transform2D};
use terrane_core::paths::CurveKind;
use terrane_core::region::{DRect, Region};
use terrane_core::registry::Registry;
use terrane_core::spec::{Locality, NodeSpec};
use terrane_core::world::WorldInfo;
use terrane_testkit::cfg::Tier;
use terrane_testkit::conformance::{Checker, check_pack};

/// Plan 2.3: every node of this pack through the conformance harness (only its own nodes; with
/// the default parameters there is no file).
#[test]
fn check_pack_conformance() {
    check_pack(register, Tier::from_env()).assert_ok();
}

#[test]
fn register_adds_every_node_with_docs() {
    let mut r = Registry::new();
    register(&mut r);
    assert!(r.problems().is_empty(), "{:?}", r.problems());
    assert_eq!(r.iter().count(), crate::NODE_COUNT);
    for n in r.iter() {
        let s = n.spec();
        assert!(s.type_id.starts_with("import."), "{}", s.type_id);
        assert!(!s.help.is_empty());
        for p in s.params {
            assert!(!p.help.is_empty(), "{}.{} has no help", s.type_id, p.id);
        }
        for a in s.actions {
            assert!(!a.help.is_empty());
        }
        let _ = Params::defaults(s.params);
    }
}

/// The labels and type ids approved in docs/names.md (and the approved action label).
#[test]
fn names_match_the_approved_list() {
    let mut r = Registry::new();
    register(&mut r);
    let s = r.spec("import.import").unwrap();
    assert_eq!(s.label, "Import");
    assert_eq!(s.actions[0].label, "Make paths from SVG");
    // The drop handler finds the node by its type id and its first file parameter.
    assert!(
        s.params
            .iter()
            .any(|p| matches!(p.kind, ParamKind::FilePath { .. }))
    );
    assert!(s.tags.contains(&"import"));
}

// ---------------------------------------------------------------------------------------------
// Test files.

/// A smooth test terrain in 0..1 at image pixel `(x, y)` of an `n x n` image (row 0 north).
fn terrain01(x: u32, y: u32, n: u32) -> f64 {
    use terrane_core::ops::fmath::sin_cos64;
    let u = (f64::from(x) + 0.5) / f64::from(n);
    let v = (f64::from(y) + 0.5) / f64::from(n);
    let (s1, _) = sin_cos64(u * 7.0 + 0.3);
    let (_, c2) = sin_cos64(v * 5.0 - 0.2);
    let (s3, _) = sin_cos64((u + v) * 11.0);
    let d = ((u - 0.5) * (u - 0.5) + (v - 0.5) * (v - 0.5)).sqrt();
    (0.45 + 0.2 * s1 * c2 + 0.08 * s3 + 0.3 * (0.5 - d).max(0.0)).clamp(0.0, 1.0)
}

fn write_png16(path: &Path, n: u32) -> Vec<u16> {
    let data: Vec<u16> = (0..n * n)
        .map(|i| quantize_u16(terrain01(i % n, i / n, n) as f32))
        .collect();
    write_png_gray16(std::fs::File::create(path).unwrap(), n, n, &data).unwrap();
    data
}

fn write_webp(path: &Path, n: u32) {
    let mut rgba = Vec::new();
    for i in 0..n * n {
        let g = (terrain01(i % n, i / n, n) * 255.0).round() as u8;
        rgba.extend_from_slice(&[g, g, g, 255]);
    }
    write_webp_rgba8(std::fs::File::create(path).unwrap(), n, n, &rgba).unwrap();
}

/// A 100 x 100 drawing: a white disc, a white rectangle, a polyline and a curve.
const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100">
<rect x="0" y="0" width="100" height="100" fill="#000000"/>
<circle cx="30" cy="30" r="15" fill="#ffffff"/>
<rect x="60" y="60" width="30" height="20" fill="#808080"/>
<polyline points="10,90 50,90 50,60" fill="none" stroke="#ffffff" stroke-width="2"/>
<path d="M 10 50 C 30 40 60 40 90 50" fill="none" stroke="#ffffff" stroke-width="3"/>
</svg>"##;

/// A square pyramid: base `[-1, 1]^2` at z = 0, apex `(0, 0, 1)`.
const PYRAMID_OBJ: &str = "# unit pyramid\n\
v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nv 0 0 1\n\
f 1 2 5\nf 2 3 5\nf 3 4 5\nf 4 1 5\nf 1 4 3\nf 1 3 2\n";

/// A cube of side 2 centred on (0, 0, 1) (z from 0 to 2).
const CUBE_OBJ: &str = "v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nv -1 -1 2\nv 1 -1 2\nv 1 1 2\nv -1 1 2\n\
f 1 3 2\nf 1 4 3\nf 5 6 7\nf 5 7 8\nf 1 2 6\nf 1 6 5\nf 2 3 7\nf 2 7 6\nf 3 4 8\nf 3 8 7\nf 4 1 5\nf 4 5 8\n";

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, text).unwrap();
    p
}

// ---------------------------------------------------------------------------------------------
// Running the node.

fn world(size: f64) -> WorldInfo {
    WorldInfo {
        rect: DRect::new(DVec2::ZERO, DVec2::splat(size)),
        height_range: (0.0, 2000.0),
        ..WorldInfo::default()
    }
}

fn params(file: &Path, set: &[(&str, ParamValue)]) -> Params {
    let mut p = Params::defaults(SPEC.params).with(
        "file",
        ParamValue::FilePath(file.to_string_lossy().into_owned()),
    );
    for (k, v) in set {
        p.set(*k, v.clone());
    }
    p
}

fn e(s: &str) -> ParamValue {
    ParamValue::Enum(s.into())
}

fn f(v: f64) -> ParamValue {
    ParamValue::Float(v)
}

struct Run {
    height: Arc<Field>,
    mask: Arc<Field>,
    color: Arc<Field>,
    warnings: Vec<String>,
}

fn run(p: &Params, w: &WorldInfo, r: Region) -> Result<Run, NodeError> {
    let mut b = MemBackend::new(&SPEC, r)
        .with_world(w.clone())
        .with_params(p)?;
    b.run(&Import)?;
    Ok(Run {
        height: b.output_field("height").unwrap().clone(),
        mask: b.output_field("mask").unwrap().clone(),
        color: b.output_field("color").unwrap().clone(),
        warnings: b.warnings().to_vec(),
    })
}

// ---------------------------------------------------------------------------------------------
// Conformance with real files.

/// The Import node reading a fixed file (the harness keeps the file parameter at its default,
/// an empty path). The spec is the real one with a smaller SVG resolution range, so the
/// harness's random sets stay quick.
struct WithFile {
    file: String,
    spec: &'static NodeSpec,
}

impl WithFile {
    fn new(file: &Path) -> WithFile {
        let params: Vec<ParamSpec> = SPEC
            .params
            .iter()
            .map(|p| {
                if p.id == "svg_px" {
                    let mut q = *p;
                    q.kind = ParamKind::Float {
                        min: 16.0,
                        max: 16384.0,
                        soft_min: 64.0,
                        soft_max: 512.0,
                        default: 256.0,
                        step: 0.0,
                        unit: terrane_core::field::Unit::Pixels,
                        log: false,
                    };
                    q
                } else {
                    *p
                }
            })
            .collect();
        let spec = NodeSpec {
            params: Box::leak(params.into_boxed_slice()),
            ..SPEC
        };
        WithFile {
            file: file.to_string_lossy().into_owned(),
            spec: Box::leak(Box::new(spec)),
        }
    }
}

impl Node for WithFile {
    fn spec(&self) -> &'static NodeSpec {
        self.spec
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        eval_file(ctx, &self.file)
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            // Documented cost (rule 11): the file is read and decoded at every evaluation.
            max_ns_per_px: Some(5000.0),
            ..ConformanceCfg::for_locality(Locality::Pointwise)
        }
    }
}

fn conform(file: &Path) {
    let rep = Checker::new(Arc::new(WithFile::new(file)))
        .tier(Tier::from_env())
        .run();
    assert!(rep.is_ok(), "{}: {}", file.display(), rep.summary());
}

#[test]
fn conformance_with_a_16_bit_png() {
    let d = tmp();
    let p = d.path().join("h.png");
    write_png16(&p, 256);
    conform(&p);
}

#[test]
fn conformance_with_a_webp() {
    let d = tmp();
    let p = d.path().join("h.webp");
    write_webp(&p, 192);
    conform(&p);
}

#[test]
fn conformance_with_an_svg() {
    let d = tmp();
    conform(&write(d.path(), "d.svg", SVG));
}

#[test]
fn conformance_with_an_obj() {
    let d = tmp();
    conform(&write(d.path(), "p.obj", PYRAMID_OBJ));
}

// ---------------------------------------------------------------------------------------------
// Definition of done.

/// The unit pyramid OBJ, rasterised top-down, is within half a pixel of the analytic pyramid:
/// every height is the analytic height at a point at most half a pixel away, and the footprint
/// edge is within half a pixel of the base.
#[test]
fn unit_pyramid_obj_within_half_a_pixel() {
    let d = tmp();
    let obj = write(d.path(), "pyramid.obj", PYRAMID_OBJ);
    let w = world(1024.0);
    // Fit inside: base [-1, 1]^2 fills the world, 512 m per mesh unit; z keeps the proportion.
    let p = params(&obj, &[("fit", e("contain")), ("low", f(0.0))]);
    let n = 256u32;
    let px = 1024.0 / f64::from(n);
    let r = Region::on_grid(px, 0, 0, n, n);
    let out = run(&p, &w, r).unwrap();
    let apex = 512.0; // 1 mesh unit
    let analytic = |x: f64, y: f64| {
        let (a, b) = ((x - 512.0).abs(), (y - 512.0).abs());
        (apex * (1.0 - a.max(b) / 512.0)).max(0.0)
    };
    let half = 0.5 * px;
    let slope = apex / 512.0; // metres per metre
    for j in 0..n {
        for i in 0..n {
            let c = r.pixel_center(i64::from(i), i64::from(j));
            let h = f64::from(out.height.get(i, j, 0).unwrap());
            let want = analytic(c.x, c.y);
            assert!(
                (h - want).abs() <= slope * half + 1e-3,
                "({i}, {j}): {h} vs {want}"
            );
        }
    }
    // Apex: the four centre pixels lie half a pixel from it.
    let top = out.height.min_max(0).unwrap().1 as f64;
    assert!((apex - top).abs() <= slope * half * 1.0001, "apex {top}");
    // The footprint covers the whole base (the world) in contain mode.
    assert!(out.mask.data().iter().all(|&m| m == 1.0));

    // A smaller placement: base 400 m wide centred; the footprint edge is within half a pixel.
    let p = params(&obj, &[("fit", e("size")), ("width", f(400.0))]);
    let out = run(&p, &w, r).unwrap();
    for j in 0..n {
        for i in 0..n {
            let c = r.pixel_center(i64::from(i), i64::from(j));
            let dist = (c.x - 512.0).abs().max((c.y - 512.0).abs()) - 200.0;
            let m = out.mask.get(i, j, 0).unwrap();
            if dist < -half {
                assert_eq!(m, 1.0, "({i}, {j}) inside");
            }
            if dist > half {
                assert_eq!(m, 0.0, "({i}, {j}) outside");
            }
        }
    }
}

/// A 16-bit PNG written from a height field and imported again gives back the same 16-bit
/// values (and, with Nearest, the same heights to the bit as the quantised field).
#[test]
fn png_16_bit_round_trip_is_exact() {
    let d = tmp();
    let png = d.path().join("h16.png");
    let n = 128u32;
    let data = write_png16(&png, n);
    let w = world(2048.0);
    let r = Region::on_grid(2048.0 / f64::from(n), 0, 0, n, n);
    let (lo, hi) = (-120.0, 3100.0);
    let norm = Norm::new(lo as f32, hi as f32);
    for filter in ["nearest", "bilinear", "bicubic"] {
        let p = params(
            &png,
            &[("low", f(lo)), ("high", f(hi)), ("filter", e(filter))],
        );
        let out = run(&p, &w, r).unwrap();
        assert!(out.warnings.iter().all(|m| !m.contains("8 bits")));
        let back = u16_from_field(&out.height, 0, norm).unwrap();
        // `u16_from_field` writes north first, as the file is.
        assert_eq!(back, data, "{filter}");
        if filter == "nearest" {
            for (k, &h) in out.height.data().iter().enumerate() {
                let (x, y) = (k as u32 % n, k as u32 / n);
                let v = data[((n - 1 - y) * n + x) as usize];
                // The decoder gives `v / 65535` as f32; the node maps it in f64.
                let want = (lo + f64::from(f32::from(v) / 65535.0) * (hi - lo)) as f32;
                assert_eq!(h.to_bits(), want.to_bits());
            }
        }
    }
}

/// Deband stays inside the quantisation interval of every 8-bit value, and makes a gentle
/// 8-bit slope closer to the true one.
#[test]
fn deband_stays_inside_the_quantisation_interval() {
    let d = tmp();
    let png = d.path().join("ramp8.png");
    let (n, m) = (256u32, 16u32);
    let truth = |x: u32| 0.3 + 0.04 * f64::from(x) / f64::from(n);
    let data: Vec<u8> = (0..n * m)
        .map(|i| (truth(i % n) * 255.0).round() as u8)
        .collect();
    write_png_gray8(std::fs::File::create(&png).unwrap(), n, m, &data).unwrap();
    let w = WorldInfo {
        rect: DRect::new(DVec2::ZERO, DVec2::new(f64::from(n), f64::from(m))),
        ..WorldInfo::default()
    };
    let r = Region::on_grid(1.0, 0, 0, n, m);
    let base = [
        ("filter", e("nearest")),
        ("low", f(0.0)),
        ("high", f(255.0)),
    ];
    let mut on = base.to_vec();
    on.push(("deband", e("auto")));
    let mut off = base.to_vec();
    off.push(("deband", e("off")));
    let a = run(&params(&png, &on), &w, r).unwrap();
    let b = run(&params(&png, &off), &w, r).unwrap();
    assert!(
        a.warnings.iter().any(|m| m.contains("8 bits")),
        "{:?}",
        a.warnings
    );
    let mut err_a = 0.0;
    let mut err_b = 0.0;
    for (k, (&ha, &hb)) in a.height.data().iter().zip(b.height.data()).enumerate() {
        // Heights are in 8-bit steps of 1 m here: the interval is +-0.5 m.
        assert!((ha - hb).abs() <= 0.5 + 1e-4, "pixel {k}: {hb} -> {ha}");
        let x = k as u32 % n;
        err_a += (f64::from(ha) - truth(x) * 255.0).abs();
        err_b += (f64::from(hb) - truth(x) * 255.0).abs();
    }
    assert!(err_a < 0.6 * err_b, "deband {err_a} vs plain {err_b}");
}

/// A missing file is a node error with a clear message (no panic, no silent flat output).
#[test]
fn a_missing_file_is_a_clear_node_error() {
    let w = world(1024.0);
    let r = Region::on_grid(16.0, 0, 0, 16, 16);
    let p = params(Path::new("/no/such/folder/height.png"), &[]);
    match run(&p, &w, r) {
        Err(NodeError::Io(msg)) => {
            assert!(msg.contains("was not found"), "{msg}");
            assert!(msg.contains("/no/such/folder/height.png"), "{msg}");
        }
        Err(other) => panic!("wrong error {other:?}"),
        Ok(_) => panic!("no error"),
    }
    // A folder and an unknown file type are errors too.
    let d = tmp();
    let p = params(d.path(), &[]);
    assert!(matches!(run(&p, &w, r), Err(NodeError::Io(m)) if m.contains("folder")));
    let txt = write(d.path(), "notes.txt", "hello");
    assert!(
        matches!(run(&params(&txt, &[]), &w, r), Err(NodeError::Io(m)) if m.contains("cannot read"))
    );
    // A broken PNG is an error, not a panic.
    let bad = write(d.path(), "bad.png", "\u{89}PNG not really");
    assert!(run(&params(&bad, &[]), &w, r).is_err());
    // No file at all: Low everywhere, with a notice.
    let none = Params::defaults(SPEC.params);
    let out = run(&none, &w, r).unwrap();
    assert!(out.height.data().iter().all(|&h| h == 0.0));
    assert!(out.warnings.iter().any(|m| m.contains("No file")));
}

/// A lossless 8-bit WebP heightmap: the heights are the 8-bit values, with the 8-bit notice.
#[test]
fn imports_a_webp_heightmap() {
    let d = tmp();
    let webp = d.path().join("h.webp");
    let n = 64u32;
    write_webp(&webp, n);
    let w = world(640.0);
    let r = Region::on_grid(10.0, 0, 0, n, n);
    let p = params(
        &webp,
        &[
            ("filter", e("nearest")),
            ("deband", e("off")),
            ("high", f(255.0)),
        ],
    );
    let out = run(&p, &w, r).unwrap();
    assert!(out.warnings.iter().any(|m| m.contains("8 bits")));
    for j in 0..n {
        for i in 0..n {
            // Luma of an RGB grey is the grey up to f32 rounding.
            let want = (terrain01(i, n - 1 - j, n) * 255.0).round() as f32;
            let got = out.height.get(i, j, 0).unwrap();
            assert!((got - want).abs() < 1e-3, "({i}, {j}): {got} vs {want}");
        }
    }
    // Colour comes out as linear grey with full alpha.
    let c = out.color.get(3, 3, 3).unwrap();
    assert_eq!(c, 1.0);
    // Deband (auto) keeps every height within half a step.
    let p = params(&webp, &[("filter", e("nearest")), ("high", f(255.0))]);
    let db = run(&p, &w, r).unwrap();
    for (a, b) in db.height.data().iter().zip(out.height.data()) {
        assert!((a - b).abs() <= 0.5 + 1e-4);
    }
}

/// An SVG drawing: the disc and the strokes are high, the black ground is low, the grey
/// rectangle is half way.
#[test]
fn imports_an_svg_drawing() {
    let d = tmp();
    let svg = write(d.path(), "drawing.svg", SVG);
    let w = world(1000.0);
    let n = 100u32;
    let r = Region::on_grid(10.0, 0, 0, n, n);
    let p = params(
        &svg,
        &[
            ("deband", e("off")),
            ("svg_px", f(400.0)),
            ("high", f(100.0)),
        ],
    );
    let out = run(&p, &w, r).unwrap();
    // SVG (30, 30) is world (300, 700): inside the disc.
    let at = |x: f64, y: f64| {
        out.height
            .get((x / 10.0) as u32, (y / 10.0) as u32, 0)
            .unwrap()
    };
    assert!((at(300.0, 700.0) - 100.0).abs() < 0.5);
    assert!(at(150.0, 300.0).abs() < 0.5, "{}", at(150.0, 300.0)); // ground
    // The grey rectangle (SVG 60..90 x 60..80): sRGB 0x80 is 128/255 of the way.
    assert!((at(750.0, 300.0) - 100.0 * 128.0 / 255.0).abs() < 0.6);
    // The mask follows the height.
    assert!((out.mask.get(30, 70, 0).unwrap() - 1.0).abs() < 1e-3);
}

/// "Make paths from SVG": the polyline, the rectangles, the disc and the curve become paths
/// with the expected knots, placed like the raster.
#[test]
fn svg_action_yields_paths_with_the_expected_knots() {
    let d = tmp();
    let svg = write(d.path(), "drawing.svg", SVG);
    let w = world(1000.0);
    let p = params(&svg, &[]);
    let r = Region::on_grid(10.0, 0, 0, 8, 8);
    let mut b = MemBackend::new(&SPEC, r)
        .with_world(w.clone())
        .with_params(&p)
        .unwrap();
    let res = b
        .run_action(&Import, "make_paths", ViewInfo::default(), None)
        .unwrap();
    let ActionResult::Paths(set) = res else {
        panic!("not paths");
    };
    // Two rectangles, a circle, a polyline and a path, in document order.
    assert_eq!(set.paths.len(), 5, "{set:#?}");
    let close = |a: DVec2, b: DVec2| (a - b).length() < 1e-6;
    let poly = &set.paths[3];
    assert_eq!(poly.kind, CurveKind::Polyline);
    assert!(!poly.closed);
    let want = [(100.0, 100.0), (500.0, 100.0), (500.0, 400.0)];
    assert_eq!(poly.knots.len(), 3);
    for (k, (x, y)) in poly.knots.iter().zip(want) {
        assert!(close(k.pos, DVec2::new(x, y)), "{:?}", k.pos);
    }
    let rect = &set.paths[2];
    assert!(rect.closed);
    let corners: Vec<DVec2> = rect.knots.iter().map(|k| k.pos).collect();
    for c in [
        (600.0, 400.0),
        (900.0, 400.0),
        (900.0, 200.0),
        (600.0, 200.0),
    ] {
        assert!(
            corners.iter().any(|&k| close(k, DVec2::new(c.0, c.1))),
            "{corners:?}"
        );
    }
    let disc = &set.paths[1];
    assert_eq!(disc.kind, CurveKind::Bezier);
    assert!(disc.closed);
    for k in &disc.knots {
        assert!(((k.pos - DVec2::new(300.0, 700.0)).length() - 150.0).abs() < 1e-6);
    }
    let curve = &set.paths[4];
    assert_eq!(curve.kind, CurveKind::Bezier);
    assert_eq!(curve.knots.len(), 2);
    assert!(close(curve.knots[0].pos, DVec2::new(100.0, 500.0)));
    assert!(close(curve.knots[0].handle_out, DVec2::new(200.0, 100.0)));
    assert!(close(curve.knots[1].pos, DVec2::new(900.0, 500.0)));
    assert!(close(curve.knots[1].handle_in, DVec2::new(-300.0, 100.0)));

    // The transform moves the paths like the raster: a quarter turn about the world centre.
    let t = Transform2D {
        rotate_deg: 90.0,
        ..Transform2D::default()
    };
    let p = params(&svg, &[("transform", ParamValue::Transform2D(t))]);
    let set = svg_paths(&svg.to_string_lossy(), &p, &w).unwrap();
    // (100, 100) turns to (900, 100) about (500, 500).
    assert!(close(set.paths[3].knots[0].pos, DVec2::new(900.0, 100.0)));
    // A non-SVG file or no file is a parameter error.
    let png = d.path().join("x.png");
    write_png16(&png, 4);
    assert!(matches!(
        svg_paths(&png.to_string_lossy(), &params(&png, &[]), &w),
        Err(NodeError::BadParam { .. })
    ));
    assert!(svg_paths("", &Params::defaults(SPEC.params), &w).is_err());
}

/// Mesh surfaces: a cube's top, bottom and thickness, and Y up.
#[test]
fn mesh_surfaces_and_up_axis() {
    let d = tmp();
    let cube = write(d.path(), "cube.obj", CUBE_OBJ);
    let w = world(1000.0);
    let r = Region::on_grid(10.0, 0, 0, 100, 100);
    // Width 500 m: 250 m per mesh unit, the cube is 500 m high; Low 100 m.
    let base = [("fit", e("size")), ("width", f(500.0)), ("low", f(100.0))];
    let get = |surface: &str| {
        let mut s = base.to_vec();
        s.push(("surface", e(surface)));
        run(&params(&cube, &s), &w, r).unwrap()
    };
    let top = get("top");
    let bot = get("bottom");
    let thick = get("thickness");
    assert_eq!(top.height.get(50, 50, 0), Some(600.0));
    assert_eq!(bot.height.get(50, 50, 0), Some(100.0));
    assert_eq!(thick.height.get(50, 50, 0), Some(600.0));
    assert_eq!(top.height.get(5, 5, 0), Some(100.0));
    assert_eq!(top.mask.get(5, 5, 0), Some(0.0));
    assert_eq!(top.mask.get(50, 50, 0), Some(1.0));
    assert_eq!(top.color.get(50, 50, 3), Some(1.0));
    // Y up: the pyramid lies on its side; seen from above it is a triangle 2 wide and 1 deep,
    // and stretch maps its height range (2 units of y) to Low..High.
    let pyr = write(d.path(), "pyr.obj", PYRAMID_OBJ);
    let p = params(&pyr, &[("up_axis", e("y")), ("high", f(800.0))]);
    let out = run(&p, &w, r).unwrap();
    let (lo, hi) = out.height.min_max(0).unwrap();
    assert!(lo >= 0.0 && hi <= 800.0 + 1e-3 && hi > 700.0, "{lo} {hi}");
}

/// The same import in tiles equals the whole, bit for bit, for an image and a mesh with a
/// transform.
#[test]
fn tiles_equal_the_whole() {
    let d = tmp();
    let png = d.path().join("h.png");
    write_png16(&png, 64);
    let obj = write(d.path(), "p.obj", PYRAMID_OBJ);
    let w = world(1000.0);
    let t = ParamValue::Transform2D(Transform2D {
        translate: [37.0, -11.0],
        rotate_deg: 23.0,
        scale: [0.8, 1.3],
    });
    let whole = Region::on_grid(7.0, 3, 5, 90, 70);
    for file in [&png, &obj] {
        for edge in ["cut", "mirror", "wrap"] {
            let p = params(file, &[("transform", t.clone()), ("edge", e(edge))]);
            let a = run(&p, &w, whole).unwrap();
            for sub in [
                Region::on_grid(7.0, 3, 5, 31, 17),
                Region::on_grid(7.0, 50, 40, 43, 35),
            ] {
                let b = run(&p, &w, sub).unwrap();
                assert!(b.height.bits_eq(&a.height.crop(&sub).unwrap()));
                assert!(b.mask.bits_eq(&a.mask.crop(&sub).unwrap()));
                assert!(b.color.bits_eq(&a.color.crop(&sub).unwrap()));
            }
        }
    }
}

/// A coarse request of a large image reads a box-averaged level: no aliasing of single pixels.
#[test]
fn coarse_requests_read_an_averaged_level() {
    let d = tmp();
    let png = d.path().join("checker.png");
    let n = 256u32;
    let data: Vec<u8> = (0..n * n)
        .map(|i| {
            if (i % n + i / n).is_multiple_of(2) {
                0
            } else {
                255
            }
        })
        .collect();
    write_png_gray8(std::fs::File::create(&png).unwrap(), n, n, &data).unwrap();
    let w = world(1024.0);
    let r = Region::on_grid(64.0, 0, 0, 16, 16);
    let p = params(&png, &[("high", f(100.0)), ("deband", e("off"))]);
    let out = run(&p, &w, r).unwrap();
    for &h in out.height.data() {
        assert!((h - 50.0).abs() < 1.0, "{h}");
    }
}

/// Deband against the true 16-bit terrain: it brings a gentle 8-bit terrain closer to the
/// truth and does not make a rough one worse.
#[test]
fn deband_helps_gentle_ground_and_spares_rough_ground() {
    let d = tmp();
    let n = 160u32;
    let w = world(f64::from(n));
    let r = Region::on_grid(1.0, 0, 0, n, n);
    for (name, scale, gain) in [("gentle", 0.04, 0.7), ("rough", 1.0, 1.02)] {
        let truth = |x: u32, y: u32| 0.3 * (1.0 - scale) + scale * terrain01(x, y, n);
        let data: Vec<u8> = (0..n * n)
            .map(|i| (truth(i % n, i / n) * 255.0).round() as u8)
            .collect();
        let png = d.path().join(format!("{name}.png"));
        write_png_gray8(std::fs::File::create(&png).unwrap(), n, n, &data).unwrap();
        let err = |deband: &str| {
            let p = params(
                &png,
                &[
                    ("filter", e("nearest")),
                    ("high", f(255.0)),
                    ("deband", e(deband)),
                ],
            );
            let out = run(&p, &w, r).unwrap();
            let mut s = 0.0;
            for (k, &h) in out.height.data().iter().enumerate() {
                let (x, y) = (k as u32 % n, n - 1 - k as u32 / n);
                let dv = f64::from(h) - truth(x, y) * 255.0;
                s += dv * dv;
            }
            (s / f64::from(n * n)).sqrt()
        };
        let (on, off) = (err("on"), err("off"));
        assert!(on < gain * off, "{name}: deband {on} vs plain {off}");
    }
}

/// M2 verification: with Cut, an image stretched over the world continues into the margin
/// outside the world (where Global nodes such as Hydraulic Erosion read their inputs) with the
/// world border values, not with Low. A Low cliff there made Hydraulic Erosion lower every
/// world border of an imported heightmap by hundreds of metres. Inside the world nothing
/// changes, and an image placed away from the world border still reads Low around it.
#[test]
fn cut_image_continues_into_the_margin_outside_the_world() {
    let d = tmp();
    let png = d.path().join("h16.png");
    write_png16(&png, 64);
    let w = world(1024.0);
    let p = params(&png, &[("low", f(100.0)), ("high", f(900.0))]);
    let n = 64u32;
    let px = 1024.0 / f64::from(n);
    let m = 8u32;
    let inner = run(&p, &w, Region::on_grid(px, 0, 0, n, n)).unwrap();
    let outer = run(
        &p,
        &w,
        Region::on_grid(px, -i64::from(m), -i64::from(m), n + 2 * m, n + 2 * m),
    )
    .unwrap();
    for j in 0..n + 2 * m {
        for i in 0..n + 2 * m {
            // The nearest world pixel of this margin pixel.
            let ci = i.saturating_sub(m).min(n - 1);
            let cj = j.saturating_sub(m).min(n - 1);
            let want = inner.height.get(ci, cj, 0).unwrap();
            let got = outer.height.get(i, j, 0).unwrap();
            let inside = (m..m + n).contains(&i) && (m..m + n).contains(&j);
            if inside {
                assert_eq!(got, want, "({i}, {j}) inside the world changed");
            } else {
                // Bicubic reads across the border pixel: the margin value is the value at the
                // border point, within the image's local variation.
                assert!(got > 150.0, "({i}, {j}) margin dropped to Low: {got}");
                assert!((got - want).abs() < 60.0, "({i}, {j}): {got} vs {want}");
            }
        }
    }
    // All four sides alike (the margin is a continuation on every side).
    let side = |f: &dyn Fn(u32) -> (u32, u32)| {
        (0..n)
            .map(f)
            .map(|(i, j)| outer.height.get(i, j, 0).unwrap())
            .sum::<f32>()
    };
    assert!(side(&|k| (m + k, 0)) > 150.0 * n as f32);
    assert!(side(&|k| (m + k, n + 2 * m - 1)) > 150.0 * n as f32);
    assert!(side(&|k| (0, m + k)) > 150.0 * n as f32);
    assert!(side(&|k| (n + 2 * m - 1, m + k)) > 150.0 * n as f32);

    // An image placed in the middle of the world: Low around it, also in the margin.
    let p = params(
        &png,
        &[("low", f(100.0)), ("fit", e("size")), ("width", f(400.0))],
    );
    let outer = run(
        &p,
        &w,
        Region::on_grid(px, -i64::from(m), -i64::from(m), n + 2 * m, n + 2 * m),
    )
    .unwrap();
    for (i, j) in [
        (0, 0),
        (n + 2 * m - 1, 0),
        (0, n + 2 * m - 1),
        (m + 2, m + 2),
    ] {
        assert_eq!(outer.height.get(i, j, 0).unwrap(), 100.0);
        assert_eq!(outer.mask.get(i, j, 0).unwrap(), 0.0);
    }
}

/// Bicubic goes past both sides of a hard edge (up to version 1.1.3, a block of 0 and 1,000 m gave
/// -79 to 1,154 m). The file has no such heights, so the result stays in the range of the image.
#[test]
fn bicubic_stays_in_the_range_of_the_image() {
    let d = tmp();
    let png = d.path().join("block.png");
    let n = 32u32;
    let block = |i: u32| u16::from((10..22).contains(&(i % n)) && (10..22).contains(&(i / n)));
    let data: Vec<u16> = (0..n * n).map(|i| block(i) * u16::MAX).collect();
    write_png_gray16(std::fs::File::create(&png).unwrap(), n, n, &data).unwrap();
    let w = world(2048.0);
    let r = Region::on_grid(4.0, 0, 0, 512, 512);
    let range = |set: &[(&str, ParamValue)]| {
        let o = run(&params(&png, set), &w, r).unwrap();
        o.height.min_max(0).unwrap()
    };
    let (low, high) = (("low", f(0.0)), ("high", f(1000.0)));
    for levels in ["map", "stretch"] {
        let set = [low.clone(), high.clone(), ("levels", e(levels))];
        assert_eq!(range(&set), (0.0, 1000.0), "{levels}");
    }
    // Low above High turns the ground over
    assert_eq!(
        range(&[("low", f(1000.0)), ("high", f(0.0))]),
        (0.0, 1000.0)
    );
    // the slope between the two is the one of Bicubic, not of Bilinear
    let at = |filter: &str| {
        let set = [low.clone(), high.clone(), ("filter", e(filter))];
        let o = run(&params(&png, &set), &w, r).unwrap();
        o.height.get(155, 256, 0).unwrap()
    };
    assert_ne!(at("bicubic"), at("bilinear"));
}

/// The range is the one of the file: metres below 0, a mark for "no data" and a pixel that is not
/// a number count too, so nothing inside the range is cut.
#[test]
fn the_range_of_a_file_with_metres_keeps_its_marks() {
    let d = tmp();
    let n = 16u32;
    let w = world(1024.0);
    let r = Region::on_grid(8.0, 0, 0, 128, 128);
    for (mark, lowest) in [(-9999.0f32, -9999.0f32), (f32::NAN, 0.0), (-20.0, -20.0)] {
        let file = d.path().join("h.r32");
        let bytes: Vec<u8> = (0..n * n)
            .map(|i| if i < 40 { mark } else { 500.0 + (i % 7) as f32 })
            .flat_map(f32::to_le_bytes)
            .collect();
        std::fs::write(&file, bytes).unwrap();
        let set = [("levels", e("metres")), ("low", f(0.0)), ("high", f(1.0))];
        let o = run(&params(&file, &set), &w, r).unwrap();
        assert_eq!(o.height.min_max(0).unwrap(), (lowest, 506.0), "{mark}");
        assert_eq!(
            o.warnings.iter().any(|m| m.contains("not numbers")),
            mark.is_nan()
        );
    }
}

/// The notice comes when the world has another shape than the image, and Fit inside world ends it.
#[test]
fn an_image_that_the_world_stretches_has_a_notice() {
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("wide.png");
    write_png_gray8(std::fs::File::create(&png).unwrap(), 8, 4, &[128; 32]).unwrap();
    let notice = |world: [f64; 2], fit: &str| {
        let w = WorldInfo {
            rect: DRect::new(DVec2::ZERO, DVec2::from(world)),
            ..WorldInfo::default()
        };
        let out = run(&params(&png, &[("fit", e(fit))]), &w, w.grid_region(16)).unwrap();
        out.warnings.iter().any(|m| m == STRETCHED_NOTICE)
    };
    assert!(!notice([800.0, 400.0], "stretch"));
    assert!(notice([800.0, 800.0], "stretch"));
    assert!(notice([800.0, 100.0], "stretch"));
    assert!(!notice([800.0, 800.0], "contain"));
    assert!(!notice([800.0, 800.0], "size"));
}
