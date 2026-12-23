//! M4 verification of the exports through the real binary: the Tempestarium export (X1, plan
//! 5.1) read back by a reader written here from the plan text alone, and the USD scene (HL25)
//! parsed and compared with the OBJ and GLB exports of the same terrain.
//!
//! The Tempestarium reader of this file does not use `terrane_core::io::tempestarium`: it decodes
//! the PNG, takes luminance times alpha, normalises from the darkest to the lightest pixel,
//! refuses a range under 2 %, calls a pixel land when its normalised value is above the typed
//! sea level, and gives land the height `(n - t) / (1 - t) x peak` (plan 5.1). The terrain it is
//! compared with is evaluated by `terrane eval` at the export's own 2000 px and averaged 2 x 2.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use terrane_core::io::image_in::read_image;

/// Side of the Tempestarium image (plan 5.1).
const IMAGE_PX: usize = 1000;
/// Evaluation pixels across the world of the export: twice the image.
const EVAL_PX: usize = 2 * IMAGE_PX;
/// Tempestarium refuses an image with less than this range (plan 5.1).
const MIN_RANGE: f64 = 0.02;
/// The height node of the N12 fixture exported here, and its sea (its Water Bodies node).
const LAKE_COUNTRY: &str = "Lake Country";
const N12_SEA_M: f64 = 0.0;

fn bin() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_terrane"));
    c.env_remove("TERRANE_THREADS")
        .env_remove("TERRANE_COMPUTE")
        .env_remove("TERRANE_GPU_STRICT");
    c
}

fn run(args: &[&str]) -> Output {
    bin().args(args).output().unwrap()
}

fn ok(o: &Output) {
    assert!(
        o.status.success(),
        "exit {:?}: {}",
        o.status.code(),
        String::from_utf8_lossy(&o.stderr)
    );
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/m2")
        .join(name)
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

fn read_json(p: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}

// ---- Tempestarium (X1) ----

/// Runs `terrane export tempestarium` and returns its settings JSON (the command must succeed).
fn export_tempestarium(project: &Path, node: &str, out: &Path, extra: &[&str]) -> Value {
    let mut args = vec![
        "export",
        "tempestarium",
        project.to_str().unwrap(),
        "--node",
        node,
        "--out",
    ];
    let out_s = s(out);
    args.push(&out_s);
    args.extend_from_slice(extra);
    ok(&run(&args));
    read_json(&out.join("tempestarium-settings.json"))
}

/// The grey values (0-255) of an 8-bit PNG as Tempestarium reads them: luminance times alpha.
fn luminance_times_alpha(png: &Path) -> Vec<f64> {
    let img = read_image(png).unwrap();
    assert_eq!((img.w as usize, img.h as usize), (IMAGE_PX, IMAGE_PX));
    let c = img.channels as usize;
    img.data
        .chunks_exact(c)
        .map(|px| {
            let (luma, alpha) = match c {
                1 => (px[0], 1.0),
                2 => (px[0], px[1]),
                3 => (0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2], 1.0),
                _ => (0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2], px[3]),
            };
            f64::from(luma * alpha) * 255.0
        })
        .collect()
}

/// What Tempestarium makes of the image: `None` when refused, else per pixel the land height in
/// metres (`None` for water).
fn tempestarium_reading(grey: &[f64], sea_pct: f64, peak_m: f64) -> Option<Vec<Option<f64>>> {
    let lo = grey.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = grey.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if (hi - lo) / 255.0 < MIN_RANGE {
        return None;
    }
    let t = sea_pct / 100.0;
    Some(
        grey.iter()
            .map(|&g| {
                let n = (g - lo) / (hi - lo);
                (n > t).then(|| (n - t) / (1.0 - t) * peak_m)
            })
            .collect(),
    )
}

/// The node's heights at the export's 2000 px, averaged 2 x 2 to the image (rows north first).
fn terrain_of_the_image(project: &Path, node: &str, dir: &Path) -> Vec<f64> {
    let exr = dir.join("terrain.exr");
    let res = EVAL_PX.to_string();
    ok(&run(&[
        "eval",
        project.to_str().unwrap(),
        "--node",
        node,
        "--res",
        &res,
        "--out",
        &s(&exr),
        "--no-hillshade",
    ]));
    let img = read_image(&exr).unwrap();
    assert_eq!((img.w as usize, img.h as usize), (EVAL_PX, EVAL_PX));
    let at = |x: usize, y: usize| f64::from(img.data[(y * EVAL_PX + x) * img.channels as usize]);
    (0..IMAGE_PX * IMAGE_PX)
        .map(|i| {
            let (x, y) = (2 * (i % IMAGE_PX), 2 * (i / IMAGE_PX));
            (at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1)) / 4.0
        })
        .collect()
}

fn warning_kinds(settings: &Value) -> BTreeSet<String> {
    settings["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["kind"].as_str().unwrap().to_string())
        .collect()
}

fn kinds(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn fraction(values: &[f64], pred: impl Fn(f64) -> bool) -> f64 {
    values.iter().filter(|&&v| pred(v)).count() as f64 / values.len() as f64
}

#[test]
fn tempestarium_export_reads_back_like_the_terrain_and_is_the_same_at_any_thread_count() {
    let dir = tempfile::tempdir().unwrap();
    let n12 = fixture("N12.terrane");
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    let settings = export_tempestarium(&n12, LAKE_COUNTRY, &a, &["--threads", "1"]);
    export_tempestarium(
        &n12,
        LAKE_COUNTRY,
        &b,
        &["--threads", "4", "--compute", "gpu"],
    );
    for f in [
        "tempestarium-height.png",
        "tempestarium-settings.txt",
        "tempestarium-settings.json",
    ] {
        assert_eq!(
            std::fs::read(a.join(f)).unwrap(),
            std::fs::read(b.join(f)).unwrap(),
            "{f} differs between 1 and 4 threads"
        );
    }

    // The values to type, from the terrain the image shows (plan 5.1 formulas).
    let terrain = terrain_of_the_image(&n12, LAKE_COUNTRY, dir.path());
    let min = terrain.iter().copied().fold(f64::INFINITY, f64::min);
    let max = terrain.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let sea = N12_SEA_M;
    assert_eq!(settings["sea_level_m"], json!(sea));
    assert!((settings["terrain_min_m"].as_f64().unwrap() - min).abs() < 1e-3);
    assert!((settings["terrain_max_m"].as_f64().unwrap() - max).abs() < 1e-3);
    let pct = (100.0 * (sea - min) / (max - min)).round();
    let peak = (max - sea).round();
    assert_eq!(settings["sea_level_pct"]["typed"], json!(pct));
    assert_eq!(settings["sea_level_pct"]["clamped"], json!(false));
    assert_eq!(settings["highest_peak_m"]["typed"], json!(peak));
    // the default world is 16.384 km wide: clamped to 200 km with the width warning
    assert_eq!(settings["world_width_km"]["exact"], json!(16.384));
    assert_eq!(settings["world_width_km"]["typed"], json!(200.0));
    assert_eq!(settings["world_width_km"]["clamped"], json!(true));
    assert_eq!(settings["latitude_deg"]["typed"], json!(45.0));
    assert_eq!(warning_kinds(&settings), kinds(&["world_width"]));

    // Tempestarium's reading of the PNG agrees with the terrain within one grey level.
    let grey = luminance_times_alpha(&a.join("tempestarium-height.png"));
    let land = tempestarium_reading(&grey, pct, peak).expect("the image is not refused");
    let coast_grey = 255.0 * pct / 100.0;
    let land_step_m = (max - sea) / (255.0 - coast_grey);
    let sea_step_m = (sea - min) / coast_grey;
    let land_fraction = land.iter().filter(|h| h.is_some()).count() as f64 / land.len() as f64;
    let most = fraction(&terrain, |h| h > sea - sea_step_m);
    let least = fraction(&terrain, |h| h > sea + land_step_m);
    assert!(
        (least..=most).contains(&land_fraction),
        "land {land_fraction} outside {least}..{most}"
    );
    let read_peak = land.iter().flatten().copied().fold(0.0, f64::max);
    assert_eq!(
        read_peak, peak,
        "the brightest pixel reads as the typed peak"
    );
    let rounding_m = (peak - (max - sea)).abs();
    for (h, read) in terrain.iter().zip(&land) {
        if let Some(read) = read {
            let err = (read - (h - sea)).abs();
            assert!(
                err <= land_step_m + rounding_m,
                "land height off by {err} m"
            );
        }
    }
}

#[test]
fn tempestarium_warnings_and_clamping() {
    let dir = tempfile::tempdir().unwrap();
    let n12 = fixture("N12.terrane");
    let low = export_tempestarium(
        &n12,
        LAKE_COUNTRY,
        &dir.path().join("low"),
        &["--sea-level", "-500", "--latitude", "80"],
    );
    assert_eq!(
        warning_kinds(&low),
        kinds(&["world_width", "sea_level", "latitude"])
    );
    assert_eq!(low["sea_level_pct"]["typed"], json!(1.0));
    assert_eq!(low["latitude_deg"]["typed"], json!(70.0));
    assert_eq!(low["latitude_deg"]["clamped"], json!(true));

    let high = export_tempestarium(
        &n12,
        LAKE_COUNTRY,
        &dir.path().join("high"),
        &["--sea-level", "2000"],
    );
    assert_eq!(
        warning_kinds(&high),
        kinds(&["world_width", "sea_level", "highest_peak"])
    );
    assert_eq!(high["sea_level_pct"]["typed"], json!(90.0));
    assert_eq!(high["highest_peak_m"]["typed"], json!(200.0));

    // A flat terrain warns, and Tempestarium would refuse its image.
    let flat_dir = dir.path().join("flat");
    let flat = export_tempestarium(&fixture("N01.terrane"), "Constant", &flat_dir, &[]);
    assert!(warning_kinds(&flat).contains("terrain_range"), "{flat}");
    let grey = luminance_times_alpha(&flat_dir.join("tempestarium-height.png"));
    assert!(tempestarium_reading(&grey, 50.0, 1000.0).is_none());

    // A non-finite flag is refused and writes nothing.
    let nan_dir = dir.path().join("nan");
    let o = run(&[
        "export",
        "tempestarium",
        &s(&n12),
        "--node",
        LAKE_COUNTRY,
        "--out",
        &s(&nan_dir),
        "--sea-level",
        "nan",
    ]);
    assert_eq!(o.status.code(), Some(1));
    assert!(!nan_dir.join("tempestarium-height.png").exists());
}

/// A copy of N01 with a `w_km` x `h_km` world.
fn n01_with_world(dir: &Path, w_km: f64, h_km: f64) -> PathBuf {
    let mut v = read_json(&fixture("N01.terrane"));
    v["world"]["rect"] = json!({"min": [0.0, 0.0], "max": [w_km * 1000.0, h_km * 1000.0]});
    let p = dir.join(format!("world-{w_km}x{h_km}.terrane"));
    std::fs::write(&p, serde_json::to_vec(&v).unwrap()).unwrap();
    p
}

/// The rows and columns of the image that hold terrain (not the grey-0 sea around it).
fn content_extent(grey: &[f64]) -> (usize, usize) {
    let rows = (0..IMAGE_PX)
        .filter(|y| (0..IMAGE_PX).any(|x| grey[y * IMAGE_PX + x] > 0.0))
        .count();
    let cols = (0..IMAGE_PX)
        .filter(|x| (0..IMAGE_PX).any(|y| grey[y * IMAGE_PX + x] > 0.0))
        .count();
    (rows, cols)
}

#[test]
fn tempestarium_non_square_worlds_type_the_width_of_the_square() {
    let dir = tempfile::tempdir().unwrap();
    // sea level 600 m keeps the noise's lowest pixels below the sea, so grey 0 is only sea
    for (w, h, rows, cols) in [(300.0, 150.0, 500, 1000), (150.0, 300.0, 1000, 500)] {
        let project = n01_with_world(dir.path(), w, h);
        let out = dir.path().join(format!("out-{w}x{h}"));
        let settings = export_tempestarium(&project, "Noise", &out, &["--sea-level", "600"]);
        let grey = luminance_times_alpha(&out.join("tempestarium-height.png"));
        let (r, c) = content_extent(&grey);
        assert!(r.abs_diff(rows) <= 1 && c.abs_diff(cols) <= 1, "{r} x {c}");
        // the image spans the longer side, so that is the width to type
        assert_eq!(
            settings["world_width_km"]["typed"],
            json!(300.0),
            "{w} x {h}"
        );
        assert!(!warning_kinds(&settings).contains("world_width"));
    }
}

// ---- USD scene (HL25) ----

/// N12 with a Palette Map colour, a Fragment Scatter and four Output nodes on River Channel's
/// height: USD scene (Z up, colour, points, two curve slots), USD scene named `y@up` (Y up; the
/// `@` tests the texture reference), Adaptive mesh OBJ and Adaptive mesh GLB.
fn usd_project(dir: &Path) -> PathBuf {
    const RIVER_GUIDE: u64 = 1;
    const RIVER_CHANNEL: u64 = 2;
    let mut v = read_json(&fixture("N12.terrane"));
    let n01 = read_json(&fixture("N01.terrane"));
    let output = n01["graph"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["type"] == "basic.output")
        .unwrap()
        .clone();
    let g = &mut v["graph"];
    let mut next = g["next_id"].as_u64().unwrap();
    let mut add = |g: &mut Value, mut node: Value| {
        node["id"] = json!(next);
        g["nodes"].as_array_mut().unwrap().push(node);
        next += 1;
        next - 1
    };
    let node = |ty: &str, label: &str, params: Value| {
        json!({"bypass": false, "label": label, "override_res": null, "pos": [0.0, 0.0],
               "type": ty, "params": params})
    };
    let palette = add(g, node("color.palette_map", "Palette", json!({})));
    let rocks = add(
        g,
        node(
            "life.fragment_scatter",
            "Rocks",
            json!({"spacing": {"t": "Float", "v": 150.0}, "size": {"t": "Float", "v": 40.0},
                   "distribution": {"t": "Enum", "v": "even"}}),
        ),
    );
    let out = |name: &str, layout: &str, extra: &[(&str, Value)]| {
        let mut o = output.clone();
        o["label"] = json!(name);
        o["params"]["name"] = json!({"t": "Text", "v": name});
        o["params"]["layout"] = json!({"t": "Enum", "v": layout});
        for (k, val) in extra {
            o["params"][*k] = val.clone();
        }
        o
    };
    let enum_v = |v: &str| json!({"t": "Enum", "v": v});
    let scene = add(g, out("scene", "usd_scene", &[]));
    let y_up = add(g, out("y@up", "usd_scene", &[("usd_up_axis", enum_v("y"))]));
    let obj = add(
        g,
        out("mesh", "adaptive_mesh", &[("format", enum_v("obj"))]),
    );
    let glb = add(
        g,
        out("meshglb", "adaptive_mesh", &[("format", enum_v("glb"))]),
    );
    g["next_id"] = json!(next);
    let edges = g["edges"].as_array_mut().unwrap();
    let mut edge = |from: u64, fp: &str, to: u64, tp: &str, slot: u64| {
        edges.push(json!({"from": {"node": from, "port": fp}, "slot": slot,
                          "to": {"node": to, "port": tp}}));
    };
    edge(RIVER_CHANNEL, "height", palette, "value", 0);
    edge(RIVER_CHANNEL, "height", rocks, "height", 0);
    for o in [scene, y_up, obj, glb] {
        edge(RIVER_CHANNEL, "height", o, "height", 0);
    }
    for o in [scene, y_up] {
        edge(palette, "color", o, "color", 0);
        edge(rocks, "points", o, "points", 0);
        edge(RIVER_CHANNEL, "path", o, "curves", 0);
        edge(RIVER_GUIDE, "path", o, "curves", 1);
    }
    let p = dir.join("usd.terrane");
    std::fs::write(&p, serde_json::to_vec_pretty(&v).unwrap()).unwrap();
    p
}

/// One prim of a `.usda` file: its body text between `{` and the closing `}` at its indent.
fn prim_body<'a>(text: &'a str, decl: &str) -> &'a str {
    let start = text.find(decl).unwrap_or_else(|| panic!("no `{decl}`"));
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let indent = &text[line_start..start];
    let open = start + text[start..].find(&format!("\n{indent}{{")).unwrap();
    let close = open + text[open..].find(&format!("\n{indent}}}")).unwrap();
    &text[open..close]
}

/// The names of the prims of a type (`def Mesh "name"`).
fn prim_names(text: &str, ty: &str) -> Vec<String> {
    let key = format!("def {ty} \"");
    text.match_indices(&key)
        .map(|(i, _)| {
            let rest = &text[i + key.len()..];
            rest[..rest.find('"').unwrap()].to_string()
        })
        .collect()
}

/// The values of the array attribute `decl = [...]` as numbers (tuples flattened).
fn array(body: &str, decl: &str) -> Vec<f64> {
    let key = format!("{decl} = [");
    let start = body.find(&key).unwrap_or_else(|| panic!("no `{decl}`")) + key.len();
    let end = start + body[start..].find(']').unwrap();
    body[start..end]
        .split(|c: char| c == ',' || c == '(' || c == ')' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .map(|t| t.parse().unwrap_or_else(|e| panic!("`{t}` in {decl}: {e}")))
        .collect()
}

/// A stage metadata value of the header (`key = value`).
fn stage_meta<'a>(text: &'a str, key: &str) -> &'a str {
    let header = &text[..text.find("\ndef ").unwrap()];
    let line = header
        .lines()
        .find(|l| l.trim_start().starts_with(&format!("{key} =")))
        .unwrap_or_else(|| panic!("no stage metadata `{key}`"));
    line.split_once('=').unwrap().1.trim()
}

/// The parts of an OBJ file: name, positions, texture coordinates, normals, triangles
/// (0-based, per part).
struct ObjPart {
    name: String,
    positions: Vec<f64>,
    uvs: Vec<f64>,
    normals: Vec<f64>,
    triangles: Vec<f64>,
}

fn read_obj(path: &Path) -> Vec<ObjPart> {
    let text = std::fs::read_to_string(path).unwrap();
    let mut parts: Vec<ObjPart> = Vec::new();
    let (mut uvs, mut normals) = (Vec::new(), Vec::new());
    let mut base = 0usize;
    let nums = |rest: &str| -> Vec<f64> {
        rest.split_whitespace()
            .map(|t| t.parse().unwrap())
            .collect()
    };
    for line in text.lines() {
        let (tag, rest) = line.split_once(' ').unwrap_or((line, ""));
        match tag {
            "o" => {
                if let Some(p) = parts.last() {
                    base += p.positions.len() / 3;
                }
                parts.push(ObjPart {
                    name: rest.to_string(),
                    positions: Vec::new(),
                    uvs: Vec::new(),
                    normals: Vec::new(),
                    triangles: Vec::new(),
                });
            }
            "v" => parts.last_mut().unwrap().positions.extend(nums(rest)),
            "vt" => uvs.extend(nums(rest)),
            "vn" => normals.extend(nums(rest)),
            "f" => {
                let p = parts.last_mut().unwrap();
                for corner in rest.split_whitespace() {
                    let i: usize = corner.split('/').next().unwrap().parse().unwrap();
                    p.triangles.push((i - 1 - base) as f64);
                }
            }
            _ => {}
        }
    }
    // texture coordinates and normals are written after all positions, one per vertex
    let mut at = 0;
    for p in &mut parts {
        let n = p.positions.len() / 3;
        p.uvs = uvs[2 * at..2 * (at + n)].to_vec();
        p.normals = normals[3 * at..3 * (at + n)].to_vec();
        at += n;
    }
    parts
}

/// The vertex count of the first accessor of each GLB mesh primitive.
fn glb_vertex_counts(path: &Path) -> Vec<u64> {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let gltf: Value = serde_json::from_slice(&bytes[20..20 + len]).unwrap();
    gltf["meshes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["primitives"].as_array().unwrap().clone())
        .map(|p| {
            let i = p["attributes"]["POSITION"].as_u64().unwrap() as usize;
            gltf["accessors"][i]["count"].as_u64().unwrap()
        })
        .collect()
}

/// `(x, y, z)` written Y up as `(x, z, -y)`.
fn y_up(v: &[f64]) -> Vec<f64> {
    v.chunks_exact(3)
        .flat_map(|p| [p[0], p[2], 0.0 - p[1]])
        .collect()
}

#[test]
fn usd_scene_matches_the_obj_and_glb_of_the_same_terrain() {
    let dir = tempfile::tempdir().unwrap();
    let project = usd_project(dir.path());
    let out = dir.path().join("out");
    ok(&run(&[
        "build",
        &s(&project),
        "--res",
        "128",
        "--tile",
        "64",
        "--out",
        &s(&out),
    ]));
    let z_text = std::fs::read_to_string(out.join("scene.usda")).unwrap();
    let y_text = std::fs::read_to_string(out.join("y@up.usda")).unwrap();
    assert!(z_text.starts_with("#usda 1.0\n"));
    for (text, axis) in [(&z_text, "\"Z\""), (&y_text, "\"Y\"")] {
        assert_eq!(stage_meta(text, "upAxis"), axis);
        assert_eq!(stage_meta(text, "metersPerUnit"), "1");
        assert_eq!(stage_meta(text, "defaultPrim"), "\"World\"");
        assert!(text.contains("def Xform \"World\""));
        // the N12 world starts at (0, 0): the root is not moved
        assert!(text.contains("double3 xformOp:translate = (0, 0, 0)"));
    }

    // Texture references: relative, and the files exist next to the stages.
    for text in [&z_text, &y_text] {
        let start = text.find("asset inputs:file = @").unwrap() + "asset inputs:file = @".len();
        let path = &text[start..start + text[start..].find('@').unwrap()];
        assert!(path.starts_with("./"), "{path} is not relative");
        let file = out.join(&path[2..]);
        assert!(file.is_file(), "{path} does not exist");
        let img = read_image(&file).unwrap();
        assert_eq!((img.w, img.h), (128, 128));
    }

    // Terrain: the same parts, vertices, triangles, normals and st as the OBJ export.
    let obj = read_obj(&out.join("mesh.obj"));
    let names = prim_names(&z_text, "Mesh");
    assert_eq!(
        names,
        obj.iter().map(|p| p.name.clone()).collect::<Vec<_>>()
    );
    assert_eq!(prim_names(&y_text, "Mesh"), names);
    let glb_counts = glb_vertex_counts(&out.join("meshglb.glb"));
    assert_eq!(glb_counts.len(), obj.len());
    for (part, glb_count) in obj.iter().zip(glb_counts) {
        let decl = format!("def Mesh \"{}\"", part.name);
        let (z, y) = (prim_body(&z_text, &decl), prim_body(&y_text, &decl));
        let points = array(z, "point3f[] points");
        assert_eq!(points, part.positions, "{}: positions", part.name);
        assert_eq!(glb_count as usize, points.len() / 3);
        assert_eq!(array(z, "int[] faceVertexIndices"), part.triangles);
        let counts = array(z, "int[] faceVertexCounts");
        assert!(counts.len() * 3 == part.triangles.len() && counts.iter().all(|&c| c == 3.0));
        assert_eq!(array(z, "normal3f[] normals"), part.normals);
        assert_eq!(array(z, "texCoord2f[] primvars:st"), part.uvs);
        // Y up: the same mesh rotated, the same triangles (the rotation keeps the winding)
        assert_eq!(array(y, "point3f[] points"), y_up(&points));
        assert_eq!(array(y, "normal3f[] normals"), y_up(&part.normals));
        assert_eq!(array(y, "int[] faceVertexIndices"), part.triangles);
        let extent = array(z, "float3[] extent");
        for p in points.chunks_exact(3) {
            for a in 0..3 {
                assert!(
                    (extent[a]..=extent[a + 3]).contains(&p[a]),
                    "extent of {decl}"
                );
            }
        }
    }
    // metres: the parts span the world (16384 m) less half a pixel (64 m) at each side
    let xs: Vec<f64> = obj
        .iter()
        .flat_map(|p| {
            p.positions
                .chunks_exact(3)
                .map(|v| v[0])
                .collect::<Vec<_>>()
        })
        .collect();
    let lowest = xs.iter().copied().fold(f64::MAX, f64::min);
    let highest = xs.iter().copied().fold(f64::MIN, f64::max);
    assert_eq!((lowest, highest), (64.0, 16384.0 - 64.0));

    // Points and curves are present and consistent with the manifest.
    let manifest = read_json(&out.join("manifest.json"));
    let files = manifest["files"].as_array().unwrap();
    let meta = |path: &str| {
        files
            .iter()
            .find(|f| f["path"] == path)
            .unwrap_or_else(|| panic!("{path} not in {manifest}"))["meta"]
            .clone()
    };
    let rocks = prim_body(&z_text, "def Points \"Rocks\"");
    let n_points = array(rocks, "int64[] ids").len();
    assert!(n_points > 0);
    assert_eq!(array(rocks, "point3f[] points").len(), 3 * n_points);
    assert_eq!(array(rocks, "float[] widths").len(), n_points);
    let scene_meta = meta("scene.usda");
    assert_eq!(scene_meta["points"], json!(n_points));
    assert_eq!(scene_meta["up_axis"], json!("z"));
    assert_eq!(meta("y@up.usda")["up_axis"], json!("y"));
    assert_eq!(scene_meta["triangles"], meta("mesh.obj")["triangles"]);
    assert_eq!(scene_meta["vertices"], meta("mesh.obj")["vertices"]);
    for curve in prim_names(&z_text, "BasisCurves") {
        let body = prim_body(&z_text, &format!("def BasisCurves \"{curve}\""));
        let counts = array(body, "int[] curveVertexCounts");
        let total: f64 = counts.iter().sum();
        assert_eq!(array(body, "point3f[] points").len() as f64, 3.0 * total);
        assert_eq!(array(body, "float[] widths").len(), counts.len());
    }
    assert_eq!(
        prim_names(&z_text, "BasisCurves"),
        ["River_Channel", "River_Guide"]
    );
}
