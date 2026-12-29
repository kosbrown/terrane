//! HL1: splat map and normal map export through the build driver (definition of done).
//!
//! The graph uses stand-ins of the real nodes (terrane-core cannot depend on a pack): a height
//! source, a mask source with a pattern per layer and an Output with the parameter ids of
//! `basic.output`. Every written file is read back: splat pixels sum to 255 / 65535 / 1, each
//! preset writes its file set, a tiled build writes the same bytes as a direct one, a tilted plane
//! gives the expected constant normal colour in both conventions, a curved surface decodes to
//! the analytic unit normals, and no PNG carries a colour-space chunk.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use terrane_core::build::driver::{BuildOptions, BuildOutcome, run_build};
use terrane_core::build::export_splat::{FLOAT_SUM_TOLERANCE, U8_TOTAL, U16_TOTAL};
use terrane_core::build::plan::{BuildInput, BuildPlan};
use terrane_core::build::profile::BuildProfile;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, ResourceTable};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::io::manifest::ExportManifest;
use terrane_core::node::Node;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue};
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

const GB: u64 = 1 << 30;
/// Build size in pixels (the default world is 4 m per pixel at this size or coarser).
const RES: u32 = 96;

// ---- stand-in nodes ----

static P_PLANE: &[ParamSpec] = &[
    ParamSpec::float("a", "A", -10.0, 10.0, 0.0),
    ParamSpec::float("b", "B", -10.0, 10.0, 0.0),
    ParamSpec::float("c", "C", -1.0, 1.0, 0.0),
];
static PLANE: NodeSpec = NodeSpec {
    params: P_PLANE,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("t.plane", "Plane", "t")
};
/// `h = a x + b y + c x^2` over world metres (x east, y north, from the world origin).
struct Plane;
impl Node for Plane {
    fn spec(&self) -> &'static NodeSpec {
        &PLANE
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let (a, b, c) = (
            ctx.p().float("a")?,
            ctx.p().float("b")?,
            ctx.p().float("c")?,
        );
        let r = ctx.region();
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(i64::from(x), i64::from(y));
            (a * p.x + b * p.y + c * p.x * p.x) as f32
        });
        ctx.set("height", f);
        Ok(())
    }
}

static P_WAVE: &[ParamSpec] = &[ParamSpec::new(
    "k",
    "K",
    ParamKind::Int {
        min: 0,
        max: 16,
        default: 0,
    },
)];
static WAVE: NodeSpec = NodeSpec {
    params: P_WAVE,
    outputs: &[OutputSpec::new("mask", "Mask", PortKind::Mask)],
    ..NodeSpec::new("t.wave", "Wave", "t")
};
/// A mask pattern per `k` on world pixels; every layer is 0 where `(gx + gy) % 5 == 0`, and
/// some values are negative or above 1 (the export must clamp and normalise them).
struct Wave;
impl Node for Wave {
    fn spec(&self) -> &'static NodeSpec {
        &WAVE
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let k = ctx.p().int("k")?;
        let [ox, oy] = ctx.world_px();
        let f = Field::from_fn(FieldKind::Mask, ctx.region(), |x, y, _| {
            let (gx, gy) = (ox + i64::from(x), oy + i64::from(y));
            if (gx + gy) % 5 == 0 {
                return 0.0;
            }
            let v = ((gx * (k + 3) + gy * (2 * k + 1)) % 13) as f32 / 9.0 - 0.2;
            v * (1.0 + k as f32 * 0.37)
        });
        ctx.set("mask", f);
        Ok(())
    }
}

static TINT: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
    ..NodeSpec::new("t.tint", "Tint", "t")
};
/// A constant encoded normal colour (OpenGL convention).
struct Tint;
/// The colour [`Tint`] writes.
const TINT_RGB: [f32; 3] = [0.25, 0.75, 0.9];
impl Node for Tint {
    fn spec(&self) -> &'static NodeSpec {
        &TINT
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let f = Field::from_fn(FieldKind::Color, ctx.region(), |_, _, c| {
            TINT_RGB.get(usize::from(c)).copied().unwrap_or(1.0)
        });
        ctx.set("color", f);
        Ok(())
    }
}

const fn choice(
    id: &'static str,
    opts: &'static [(&'static str, &'static str)],
    d: &'static str,
) -> ParamSpec {
    ParamSpec::new(
        id,
        id,
        ParamKind::Enum {
            options: opts,
            default: d,
        },
    )
}
static OUT_PARAMS: &[ParamSpec] = &[
    choice(
        "port",
        &[
            ("height", "H"),
            ("mask", "M"),
            ("color", "C"),
            ("points", "P"),
        ],
        "height",
    ),
    ParamSpec::new("name", "Name", ParamKind::Text),
    choice("format", &[("png", "P"), ("exr", "E"), ("raw", "R")], "png"),
    choice(
        "depth",
        &[("u8", "8"), ("u16", "16"), ("f16", "h"), ("f32", "f")],
        "u16",
    ),
    choice(
        "layout",
        &[
            ("single", "S"),
            ("tiles", "T"),
            ("splat", "Sp"),
            ("normal_map", "N"),
        ],
        "single",
    ),
    ParamSpec::new(
        "tile_size",
        "Tile",
        ParamKind::Int {
            min: 16,
            max: 16384,
            default: 1024,
        },
    ),
    ParamSpec::new("shared_edge", "Shared", ParamKind::Bool { default: false }),
    ParamSpec::new("y_up", "Up", ParamKind::Bool { default: false }),
    ParamSpec::new("naming", "Naming", ParamKind::Text),
    choice(
        "normalization",
        &[("world", "W"), ("measured", "M")],
        "world",
    ),
    ParamSpec::new("skirt", "Skirt", ParamKind::Bool { default: false }),
    choice(
        "splat_preset",
        &[("unity", "U"), ("unreal", "R"), ("godot", "G")],
        "unity",
    ),
    choice(
        "normal_convention",
        &[("opengl", "O"), ("directx", "D")],
        "opengl",
    ),
    ParamSpec::float("normal_strength", "Strength", 0.0, 100.0, 1.0),
];
static OUT: NodeSpec = NodeSpec {
    tags: &["output"],
    params: OUT_PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height).optional(),
        InputSpec::new("color", "Color", PortKind::Color).optional(),
        InputSpec::new("layers", "Layers", PortKind::Mask).variadic(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("color", "Color", PortKind::Color),
    ],
    ..NodeSpec::new("t.output", "Output", "t")
};
/// A stand-in of `basic.output`: passes Height and Color through.
struct Out;
impl Node for Out {
    fn spec(&self) -> &'static NodeSpec {
        &OUT
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        for (id, kind) in [("height", FieldKind::Height), ("color", FieldKind::Color)] {
            if ctx.wants(id) {
                let f = match ctx.field(id) {
                    Some(f) => f.crop(&r)?,
                    None => Field::new(kind, r),
                };
                ctx.set(id, f);
            }
        }
        Ok(())
    }
}

// ---- rig ----

fn executor() -> ParallelExecutor {
    let mut reg = Registry::new();
    reg.add(Plane);
    reg.add(Wave);
    reg.add(Tint);
    reg.add(Out);
    assert!(reg.problems().is_empty(), "{:?}", reg.problems());
    ParallelExecutor::new(Arc::new(Engine::new(Arc::new(reg), Budget::new(GB))))
}

fn wire(g: &mut GraphDoc, from: (NodeId, &str), to: (NodeId, &str), slot: u32) {
    g.connect(Edge {
        from: PortRef::new(from.0, from.1),
        to: PortRef::new(to.0, to.1),
        slot,
    })
    .unwrap();
}

fn output(g: &mut GraphDoc, name: &str, params: &[(&str, &str)], strength: f64) -> NodeId {
    let mut n = NodeDoc::new("t.output");
    n.params.set("name", ParamValue::Text(name.into()));
    n.params.set("normal_strength", ParamValue::Float(strength));
    for (k, v) in params {
        n.params.set(*k, ParamValue::Enum((*v).into()));
    }
    g.add_node(n)
}

fn plane(g: &mut GraphDoc, a: f64, b: f64, c: f64) -> NodeId {
    let mut n = NodeDoc::new("t.plane");
    for (k, v) in [("a", a), ("b", b), ("c", c)] {
        n.params.set(k, ParamValue::Float(v));
    }
    g.add_node(n)
}

/// `n` mask sources wired into the `layers` input of `out`, in slot order.
fn wire_layers(g: &mut GraphDoc, out: NodeId, n: u32) {
    for k in 0..n {
        let mut w = NodeDoc::new("t.wave");
        w.params.set("k", ParamValue::Int(i64::from(k)));
        let w = g.add_node(w);
        wire(g, (w, "mask"), (out, "layers"), k);
    }
}

/// Builds `g` at [`RES`] with tile size `tile` into `dir`.
fn build(g: &GraphDoc, tile: u32, dir: &Path) -> ExportManifest {
    build_at(g, RES, tile, dir)
}

/// Builds `g` at `res` with tile size `tile` into `dir`.
fn build_at(g: &GraphDoc, res: u32, tile: u32, dir: &Path) -> ExportManifest {
    let ex = executor();
    let snap = GraphSnapshot::new(g.clone(), 1);
    let profile = BuildProfile {
        tile,
        ..BuildProfile::new("test", res, res.min(1024))
    };
    let plan = BuildPlan::new(&BuildInput {
        engine: ex.engine(),
        graph: &snap,
        world: WorldInfo::default(),
        resources: Arc::new(ResourceTable::new()),
        profile: &profile,
        threads: 2,
        compute: None,
        budget: GB,
        variant: 0,
    })
    .unwrap();
    let opts = BuildOptions {
        out_dir: dir.to_path_buf(),
        ..BuildOptions::default()
    };
    let rep = run_build(&ex, &snap, &plan, &opts, &CancelToken::new()).unwrap();
    assert_eq!(rep.outcome, BuildOutcome::Complete);
    let m = ExportManifest::read(dir).unwrap();
    assert!(m.verify(dir).is_empty());
    m
}

fn file_hashes(m: &ExportManifest) -> BTreeMap<String, String> {
    m.files
        .iter()
        .map(|f| (f.path.clone(), f.blake3.clone()))
        .collect()
}

// ---- readers ----

/// A decoded PNG: size, channels, samples (16-bit as u16, 8-bit widened), north first.
struct Png {
    w: u32,
    h: u32,
    channels: usize,
    data: Vec<u32>,
}

impl Png {
    fn px(&self, x: u32, y: u32, c: usize) -> u32 {
        self.data[(y as usize * self.w as usize + x as usize) * self.channels + c]
    }
}

fn read_png(path: &Path) -> Png {
    let bytes = std::fs::read(path).unwrap();
    for chunk in chunk_types(&bytes) {
        assert!(
            !["sRGB", "gAMA", "cHRM", "iCCP"].contains(&chunk.as_str()),
            "{} carries a colour-space chunk {chunk}",
            path.display()
        );
    }
    let mut r = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut buf = vec![0u8; r.output_buffer_size().unwrap()];
    let info = r.next_frame(&mut buf).unwrap();
    let channels = info.color_type.samples();
    let data = match info.bit_depth {
        png::BitDepth::Sixteen => buf[..info.buffer_size()]
            .chunks(2)
            .map(|b| u32::from(u16::from_be_bytes([b[0], b[1]])))
            .collect(),
        _ => buf[..info.buffer_size()]
            .iter()
            .map(|&b| u32::from(b))
            .collect(),
    };
    Png {
        w: info.width,
        h: info.height,
        channels,
        data,
    }
}

/// The chunk types of a PNG file, in order.
fn chunk_types(bytes: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = 8;
    while at + 8 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        out.push(String::from_utf8_lossy(&bytes[at + 4..at + 8]).into_owned());
        at += 12 + len;
    }
    out
}

/// Every pixel's sum over all channels of all files (north first).
fn pixel_sums(files: &[Png]) -> Vec<u64> {
    let (w, h) = (files[0].w, files[0].h);
    let mut sums = vec![0u64; (w * h) as usize];
    for f in files {
        assert_eq!((f.w, f.h), (w, h));
        for y in 0..h {
            for x in 0..w {
                for c in 0..f.channels {
                    sums[(y * w + x) as usize] += u64::from(f.px(x, y, c));
                }
            }
        }
    }
    sums
}

// ---- tests ----

/// The graph of a splat set of `n` layers with the given preset and depth.
fn splat_graph(n: u32, preset: &str, format: &str, depth: &str) -> GraphDoc {
    let mut g = GraphDoc::new();
    let out = output(
        &mut g,
        "isle",
        &[
            ("layout", "splat"),
            ("splat_preset", preset),
            ("format", format),
            ("depth", depth),
        ],
        1.0,
    );
    wire_layers(&mut g, out, n);
    g
}

#[test]
fn every_preset_writes_its_file_set_and_every_pixel_sums_to_full_weight() {
    let cases: [(&str, &str, &[&str], u32); 4] = [
        (
            "unity",
            "u8",
            &["isle_alphamap0.png", "isle_alphamap1.png"],
            U8_TOTAL,
        ),
        (
            "godot",
            "u8",
            &["isle_splat0.png", "isle_splat1.png"],
            U8_TOTAL,
        ),
        (
            "unreal",
            "u8",
            &[
                "isle_layer0.png",
                "isle_layer1.png",
                "isle_layer2.png",
                "isle_layer3.png",
                "isle_layer4.png",
            ],
            U8_TOTAL,
        ),
        (
            "unity",
            "u16",
            &["isle_alphamap0.png", "isle_alphamap1.png"],
            U16_TOTAL,
        ),
    ];
    for (preset, depth, names, total) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let m = build(&splat_graph(5, preset, "png", depth), 32, tmp.path());
        let mut listed: Vec<&str> = m.files.iter().map(|f| f.path.as_str()).collect();
        listed.sort_unstable();
        let mut want: Vec<&str> = names.to_vec();
        want.push("isle_splat.json");
        want.sort_unstable();
        assert_eq!(listed, want, "{preset} {depth}");
        let files: Vec<Png> = names
            .iter()
            .map(|n| read_png(&tmp.path().join(n)))
            .collect();
        assert_eq!(files[0].channels, if preset == "unreal" { 1 } else { 4 });
        assert_eq!((files[0].w, files[0].h), (RES, RES));
        let sums = pixel_sums(&files);
        assert!(
            sums.iter().all(|&s| s == u64::from(total)),
            "{preset} {depth}"
        );
        // a pixel where every mask is 0 goes wholly to the first layer (world pixel 0, 0 is the
        // south-west corner, the last row of the file)
        assert_eq!(files[0].px(0, RES - 1, 0), total);
        // the unused channels of the last RGBA image stay 0
        if preset != "unreal" {
            assert!((0..RES).all(|x| files[1].px(x, 7, 1) == 0 && files[1].px(x, 7, 3) == 0));
        }
        let side: serde_json::Value =
            serde_json::from_slice(&std::fs::read(tmp.path().join("isle_splat.json")).unwrap())
                .unwrap();
        assert_eq!(side["preset"], preset);
        assert_eq!(side["layers"].as_array().unwrap().len(), 5);
        assert_eq!(side["sum"], total);
    }
}

/// Masks in slots 0, 2 and 5: material 1 has no wire. Material 2 stays in channel B and in
/// `isle_layer2`, and material 5 in the second file.
#[test]
fn an_empty_layer_slot_keeps_the_channel_of_the_other_materials() {
    for (preset, tile) in [("unity", 128), ("unity", 32), ("unreal", 32)] {
        let mut g = splat_graph(6, preset, "png", "u8");
        g.edges.retain(|e| [0, 2, 5].contains(&e.slot));
        let tmp = tempfile::tempdir().unwrap();
        let m = build(&g, tile, tmp.path());
        let side: serde_json::Value =
            serde_json::from_slice(&std::fs::read(tmp.path().join("isle_splat.json")).unwrap())
                .unwrap();
        let index: Vec<u64> = side["layers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["index"].as_u64().unwrap())
            .collect();
        assert_eq!(index, [0, 2, 5], "{preset}");
        let read = |name: &str| read_png(&tmp.path().join(name));
        let files = if preset == "unreal" {
            assert_eq!(m.files.len(), 4, "no file for an empty slot");
            vec![
                read("isle_layer0.png"),
                read("isle_layer2.png"),
                read("isle_layer5.png"),
            ]
        } else {
            let files = vec![read("isle_alphamap0.png"), read("isle_alphamap1.png")];
            let any = |f: &Png, c| (0..RES).any(|x| f.px(x, 7, c) > 0);
            assert!(any(&files[0], 2) && any(&files[1], 1));
            assert!(!any(&files[0], 1) && !any(&files[0], 3) && !any(&files[1], 0));
            files
        };
        assert!(
            pixel_sums(&files).iter().all(|&s| s == u64::from(U8_TOTAL)),
            "{preset}"
        );
    }
}

#[test]
fn float_splat_pixels_sum_to_one() {
    let tmp = tempfile::tempdir().unwrap();
    build(&splat_graph(6, "godot", "exr", "f32"), 32, tmp.path());
    let mut sums = vec![0.0f64; (RES * RES) as usize];
    for name in ["isle_splat0.exr", "isle_splat1.exr"] {
        let img =
            terrane_core::io::image_in::decode_exr(&std::fs::read(tmp.path().join(name)).unwrap())
                .unwrap();
        assert_eq!((img.w, img.h, img.channels), (RES, RES, 4));
        for (i, s) in sums.iter_mut().enumerate() {
            for c in 0..4 {
                let v = img.data[i * 4 + c];
                assert!(v >= 0.0);
                *s += f64::from(v);
            }
        }
    }
    let worst = sums.iter().map(|s| (s - 1.0).abs()).fold(0.0, f64::max);
    assert!(worst <= FLOAT_SUM_TOLERANCE, "worst {worst}");
}

#[test]
fn a_tiled_build_writes_the_same_files_as_a_direct_build() {
    let mut g = splat_graph(5, "unity", "png", "u8");
    let h = plane(&mut g, 0.3, -0.2, 1e-5);
    let n = output(
        &mut g,
        "isle",
        &[("layout", "normal_map"), ("depth", "u16")],
        2.0,
    );
    wire(&mut g, (h, "height"), (n, "height"), 0);
    let direct = tempfile::tempdir().unwrap();
    let tiled = tempfile::tempdir().unwrap();
    let a = file_hashes(&build(&g, RES, direct.path()));
    let b = file_hashes(&build(&g, 16, tiled.path()));
    assert!(a.contains_key("isle_normal.png") && a.contains_key("isle_alphamap1.png"));
    assert_eq!(a, b);
}

/// The 8-bit colour of the normal of a plane rising `slope` metres per metre to the east.
fn tilted_colour(slope: f64) -> [u32; 3] {
    let len = (1.0 + slope * slope).sqrt();
    let enc = |v: f64| ((0.5 + 0.5 * v) * 255.0).round() as u32;
    [enc(-slope / len), enc(0.0), enc(1.0 / len)]
}

#[test]
fn a_plane_tilted_along_x_gives_a_constant_normal_colour_in_both_conventions() {
    let mut g = GraphDoc::new();
    let h = plane(&mut g, 0.5, 0.0, 0.0);
    let gl = output(
        &mut g,
        "gl",
        &[("layout", "normal_map"), ("depth", "u8")],
        1.0,
    );
    let dx = output(
        &mut g,
        "dx",
        &[
            ("layout", "normal_map"),
            ("depth", "u8"),
            ("normal_convention", "directx"),
        ],
        1.0,
    );
    let steep = output(
        &mut g,
        "steep",
        &[("layout", "normal_map"), ("depth", "u8")],
        4.0,
    );
    for o in [gl, dx, steep] {
        wire(&mut g, (h, "height"), (o, "height"), 0);
    }
    let tmp = tempfile::tempdir().unwrap();
    build(&g, 32, tmp.path());
    for (name, slope) in [("gl", 0.5), ("dx", 0.5), ("steep", 2.0)] {
        let png = read_png(&tmp.path().join(format!("{name}_normal.png")));
        assert_eq!(png.channels, 3);
        let want = tilted_colour(slope);
        assert_eq!(want[1], 128);
        for y in 0..png.h {
            for x in 0..png.w {
                let got = [png.px(x, y, 0), png.px(x, y, 1), png.px(x, y, 2)];
                assert_eq!(got, want, "{name} at {x},{y}");
            }
        }
    }
}

#[test]
fn a_slope_to_the_north_flips_green_between_the_conventions() {
    let mut g = GraphDoc::new();
    let h = plane(&mut g, 0.0, 1.0, 0.0);
    let gl = output(
        &mut g,
        "gl",
        &[("layout", "normal_map"), ("depth", "u8")],
        1.0,
    );
    let dx = output(
        &mut g,
        "dx",
        &[
            ("layout", "normal_map"),
            ("depth", "u8"),
            ("normal_convention", "directx"),
        ],
        1.0,
    );
    for o in [gl, dx] {
        wire(&mut g, (h, "height"), (o, "height"), 0);
    }
    let tmp = tempfile::tempdir().unwrap();
    build(&g, 32, tmp.path());
    let gl = read_png(&tmp.path().join("gl_normal.png"));
    let dx = read_png(&tmp.path().join("dx_normal.png"));
    // the surface faces south: the normal's y is negative, OpenGL green is below the middle
    let g_gl = gl.px(5, 5, 1);
    let g_dx = dx.px(5, 5, 1);
    assert!(g_gl < 128 && g_dx > 128, "{g_gl} {g_dx}");
    assert_eq!(g_gl + g_dx, 255);
}

#[test]
fn a_curved_surface_decodes_to_the_analytic_unit_normals() {
    // h = c x^2: dh/dx = 2 c x exactly (central differences are exact on a parabola)
    let c = 1e-5;
    let mut g = GraphDoc::new();
    let h = plane(&mut g, 0.0, 0.0, c);
    let o = output(
        &mut g,
        "curve",
        &[("layout", "normal_map"), ("depth", "u16")],
        1.0,
    );
    wire(&mut g, (h, "height"), (o, "height"), 0);
    let tmp = tempfile::tempdir().unwrap();
    build(&g, 32, tmp.path());
    let png = read_png(&tmp.path().join("curve_normal.png"));
    let rect = WorldInfo::default().rect;
    let px = (rect.max.x - rect.min.x) / f64::from(RES);
    let origin = rect.min.x;
    let mut worst = 0.0f64;
    for y in 0..png.h {
        for x in 1..png.w - 1 {
            let n: Vec<f64> = (0..3)
                .map(|ch| f64::from(png.px(x, y, ch)) / f64::from(U16_TOTAL) * 2.0 - 1.0)
                .collect();
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((len - 1.0).abs() < 1e-4, "length {len}");
            let xm = origin + (f64::from(x) + 0.5) * px;
            let slope = 2.0 * c * xm;
            let l = (1.0 + slope * slope).sqrt();
            let want = [-slope / l, 0.0, 1.0 / l];
            for k in 0..3 {
                worst = worst.max((n[k] - want[k]).abs());
            }
        }
    }
    assert!(worst < 1e-4, "worst {worst}");
}

#[test]
fn a_wired_normal_colour_is_only_encoded() {
    let mut g = GraphDoc::new();
    let t = g.add_node(NodeDoc::new("t.tint"));
    let gl = output(
        &mut g,
        "baked",
        &[("layout", "normal_map"), ("depth", "u8"), ("port", "color")],
        7.0,
    );
    let dx = output(
        &mut g,
        "baked_dx",
        &[
            ("layout", "normal_map"),
            ("depth", "u8"),
            ("port", "color"),
            ("normal_convention", "directx"),
        ],
        1.0,
    );
    for o in [gl, dx] {
        wire(&mut g, (t, "color"), (o, "color"), 0);
    }
    let tmp = tempfile::tempdir().unwrap();
    build(&g, 32, tmp.path());
    let q = |v: f32| (f64::from(v) * 255.0).round() as u32;
    let gl = read_png(&tmp.path().join("baked_normal.png"));
    let dx = read_png(&tmp.path().join("baked_dx_normal.png"));
    assert_eq!(
        [gl.px(3, 3, 0), gl.px(3, 3, 1), gl.px(3, 3, 2)],
        TINT_RGB.map(q)
    );
    assert_eq!(dx.px(3, 3, 1), q(1.0 - TINT_RGB[1]));
}

/// Speed of a 2048 px build with an 8-layer 8-bit Unity splat set and a 16-bit normal map
/// (stand-in sources, so the time is mostly store and export). Run by hand:
/// `cargo test --release -p terrane-core --test splat_export -- --ignored --nocapture`.
#[test]
#[ignore]
fn speed_at_2048() {
    let mut g = splat_graph(8, "unity", "png", "u8");
    let h = plane(&mut g, 0.3, -0.2, 1e-5);
    let n = output(
        &mut g,
        "isle",
        &[("layout", "normal_map"), ("depth", "u16")],
        1.0,
    );
    wire(&mut g, (h, "height"), (n, "height"), 0);
    let tmp = tempfile::tempdir().unwrap();
    let t = std::time::Instant::now();
    let m = build_at(&g, 2048, 512, tmp.path());
    eprintln!(
        "2048 px, 8 splat layers + normal map: {:.2} s, {} files",
        t.elapsed().as_secs_f64(),
        m.files.len()
    );
}
