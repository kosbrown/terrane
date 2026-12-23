//! Adaptive mesh export (HL10) through the build driver, files read back.
//!
//! Stand-in nodes write known heights; the GLB is checked three ways: a small reader of the
//! GLB container (header, chunk order, alignment, lengths), the `gltf` crate's reader, and an
//! independent rasterisation of the read-back triangles over every grid point of the build.
//!
//! Measurements (ignored): `cargo test --release -p terrane-core --test mesh_adaptive --
//! --ignored --nocapture` prints triangle counts and times for docs/nodes/basic.md.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use terrane_core::build::driver::{BuildOptions, BuildOutcome, run_build};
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
use terrane_core::io::mesh_in::decode_obj;
use terrane_core::node::Node;
use terrane_core::ops::fmath::{cos64, sin64};
use terrane_core::params::{ParamKind, ParamSpec, ParamValue};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

const GB: u64 = 1 << 30;
/// Build size in pixels: three 32 px store tiles and a 1 px remainder in each direction; the
/// mesh tiles span grid points 0..=32, 32..=64 and 64..=96 (the remainder joins the last).
const RES: u32 = 97;
/// Store tile size of the tiled builds.
const TILE: u32 = 32;
/// Slack for f32 positions and heights read back from the file (metres; heights below 1000 m).
const F32_SLACK_M: f64 = 1e-3;

// ---- stand-in nodes ----

static P_HILLS: &[ParamSpec] = &[
    ParamSpec::float("amp", "Amp", 0.0, 1000.0, 0.0),
    ParamSpec::float("detail", "Detail", 0.0, 1000.0, 0.0),
];
static HILLS: NodeSpec = NodeSpec {
    params: P_HILLS,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("t.hills", "Hills", "t")
};
/// Smooth hills of amplitude `amp` metres over world metres, plus `detail` metres of fine
/// ripples (octaves of rotated sines); both 0 is flat.
struct Hills;
impl Node for Hills {
    fn spec(&self) -> &'static NodeSpec {
        &HILLS
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let (amp, detail) = (ctx.p().float("amp")?, ctx.p().float("detail")?);
        let r = ctx.region();
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            hills(&r, x, y, amp) + ripples(&r, x, y, detail)
        });
        ctx.set("height", f);
        Ok(())
    }
}

/// The height [`Hills`] writes at pixel `(x, y)` of `r`.
fn hills(r: &Region, x: u32, y: u32, amp: f64) -> f32 {
    let p = r.pixel_center(i64::from(x), i64::from(y));
    let h = sin64(p.x / 1500.0) + 0.7 * cos64(p.y / 2100.0) + 0.4 * sin64(p.x * p.y / 2.0e7);
    (amp * (h + 2.1)) as f32
}

/// Octaves of rotated sines: a rough surface for the measurements.
fn ripples(r: &Region, x: u32, y: u32, detail: f64) -> f32 {
    if detail == 0.0 {
        return 0.0;
    }
    let p = r.pixel_center(i64::from(x), i64::from(y));
    let mut sum = 0.0;
    let (mut wavelength, mut weight, mut angle) = (900.0, 1.0, 0.3);
    for _ in 0..7 {
        let along = p.x * cos64(angle) + p.y * sin64(angle);
        sum += weight * sin64(along / wavelength).abs();
        wavelength *= 0.47;
        weight *= 0.55;
        angle += 1.1;
    }
    (detail * sum) as f32
}

static TINT: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
    ..NodeSpec::new("t.tint", "Tint", "t")
};
/// A colour that changes west to east.
struct Tint;
impl Node for Tint {
    fn spec(&self) -> &'static NodeSpec {
        &TINT
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let [ox, _] = ctx.world_px();
        let f = Field::from_fn(FieldKind::Color, ctx.region(), |x, _, c| match c {
            0 => ((ox + i64::from(x)) % 97) as f32 / 96.0,
            1 => 0.5,
            2 => 0.25,
            _ => 1.0,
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
    choice("port", &[("height", "H"), ("color", "C")], "height"),
    ParamSpec::new("name", "Name", ParamKind::Text),
    choice("format", &[("glb", "G"), ("obj", "O"), ("png", "P")], "glb"),
    choice("depth", &[("u8", "8"), ("u16", "16")], "u16"),
    choice(
        "layout",
        &[("single", "S"), ("adaptive_mesh", "A")],
        "adaptive_mesh",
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
    choice("normalization", &[("world", "W")], "world"),
    ParamSpec::new("skirt", "Skirt", ParamKind::Bool { default: false }),
    ParamSpec::float("mesh_error", "Max Error", 0.0, 10000.0, 1.0),
    ParamSpec::new(
        "mesh_triangles",
        "Max Triangles",
        ParamKind::Int {
            min: 2,
            max: 50_000_000,
            default: 1_000_000,
        },
    ),
];
static OUT: NodeSpec = NodeSpec {
    tags: &["output"],
    params: OUT_PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height).optional(),
        InputSpec::new("color", "Color", PortKind::Color).optional(),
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
    reg.add(Hills);
    reg.add(Tint);
    reg.add(Out);
    assert!(reg.problems().is_empty(), "{:?}", reg.problems());
    ParallelExecutor::new(Arc::new(Engine::new(Arc::new(reg), Budget::new(GB))))
}

/// The mesh settings of a test graph.
#[derive(Clone, Copy)]
struct MeshCase {
    amp: f64,
    detail: f64,
    max_error: f64,
    max_triangles: i64,
    format: &'static str,
    textured: bool,
}

impl Default for MeshCase {
    fn default() -> Self {
        Self {
            amp: 120.0,
            detail: 0.0,
            max_error: 2.0,
            max_triangles: 1_000_000,
            format: "glb",
            textured: false,
        }
    }
}

fn graph(case: MeshCase) -> GraphDoc {
    let mut g = GraphDoc::new();
    let mut hills = NodeDoc::new("t.hills");
    hills.params.set("amp", ParamValue::Float(case.amp));
    hills.params.set("detail", ParamValue::Float(case.detail));
    let hills = g.add_node(hills);
    let mut out = NodeDoc::new("t.output");
    out.params.set("name", ParamValue::Text("isle".into()));
    out.params
        .set("format", ParamValue::Enum(case.format.into()));
    out.params
        .set("mesh_error", ParamValue::Float(case.max_error));
    out.params
        .set("mesh_triangles", ParamValue::Int(case.max_triangles));
    let out = g.add_node(out);
    wire(&mut g, (hills, "height"), (out, "height"));
    if case.textured {
        let tint = g.add_node(NodeDoc::new("t.tint"));
        wire(&mut g, (tint, "color"), (out, "color"));
    }
    g
}

fn wire(g: &mut GraphDoc, from: (NodeId, &str), to: (NodeId, &str)) {
    g.connect(Edge {
        from: PortRef::new(from.0, from.1),
        to: PortRef::new(to.0, to.1),
        slot: 0,
    })
    .unwrap();
}

/// Builds `g` at `res` with store tiles of `tile` and `threads` threads into `dir`.
fn build(g: &GraphDoc, res: u32, tile: u32, threads: u32, dir: &Path) -> ExportManifest {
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
        threads,
        compute: None,
        budget: 4 * GB,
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

/// The build region of [`build`] at `res` (the default world, whole).
fn build_region(res: u32) -> Region {
    Region::on_grid(16_384.0 / f64::from(res), 0, 0, res, res)
}

// ---- a small GLB container reader (glTF 2.0, 4.4) ----

/// The two chunks of a GLB file, checked against the container rules.
struct GlbChunks {
    json: serde_json::Value,
    bin: Vec<u8>,
}

fn read_glb_container(bytes: &[u8]) -> GlbChunks {
    let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()) as usize;
    assert_eq!(&bytes[0..4], b"glTF", "magic");
    assert_eq!(u32_at(4), 2, "version");
    assert_eq!(u32_at(8), bytes.len(), "header length");
    let json_len = u32_at(12);
    assert_eq!(&bytes[16..20], b"JSON", "first chunk is JSON");
    assert_eq!(json_len % 4, 0, "JSON chunk padded to 4 bytes");
    let json_end = 20 + json_len;
    let bin_len = u32_at(json_end);
    assert_eq!(
        &bytes[json_end + 4..json_end + 8],
        b"BIN\0",
        "second chunk is BIN"
    );
    assert_eq!(bin_len % 4, 0, "BIN chunk padded to 4 bytes");
    assert_eq!(json_end + 8 + bin_len, bytes.len(), "no bytes after BIN");
    let json = serde_json::from_slice(&bytes[20..json_end]).unwrap();
    GlbChunks {
        json,
        bin: bytes[json_end + 8..].to_vec(),
    }
}

// ---- the mesh as read back ----

/// One primitive read back with the gltf crate, in z-up build coordinates.
struct Part {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    triangles: Vec<[u32; 3]>,
}

fn read_parts(bytes: &[u8]) -> Vec<Part> {
    let g = gltf::Gltf::from_slice(bytes).unwrap();
    let buffers = gltf::import_buffers(&g.document, None, g.blob.clone()).unwrap();
    let mesh = g.document.meshes().next().unwrap();
    mesh.primitives()
        .map(|prim| {
            assert_eq!(prim.mode(), gltf::mesh::Mode::Triangles);
            let r = prim.reader(|b| Some(&buffers[b.index()]));
            let idx: Vec<u32> = r.read_indices().unwrap().into_u32().collect();
            Part {
                // glTF (x, y up, -north) back to (x, north, z up).
                positions: r
                    .read_positions()
                    .unwrap()
                    .map(|p| [p[0], -p[2], p[1]])
                    .collect(),
                normals: r
                    .read_normals()
                    .unwrap()
                    .map(|n| [n[0], -n[2], n[1]])
                    .collect(),
                uvs: r.read_tex_coords(0).unwrap().into_f32().collect(),
                triangles: idx.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect(),
            }
        })
        .collect()
}

/// Grid point of a read-back position (positions are pixel centres minus the world origin).
fn grid_point(region: &Region, p: [f32; 3]) -> [i64; 2] {
    let g = |v: f32| (f64::from(v) / region.px - 0.5).round() as i64;
    [g(p[0]), g(p[1])]
}

fn orient(a: [i64; 2], b: [i64; 2], c: [i64; 2]) -> i64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// For every grid point covered by a triangle: the largest |height - mesh|. Also returns how
/// many grid points were covered (each counted once).
fn rasterised_error(region: &Region, parts: &[Part], amp: f64) -> (f64, usize) {
    let mut covered = BTreeSet::new();
    let mut worst = 0.0f64;
    for part in parts {
        for t in &part.triangles {
            let p = t.map(|i| part.positions[i as usize]);
            let [a, b, c] = p.map(|q| grid_point(region, q));
            let area = orient(a, b, c);
            assert!(
                area > 0,
                "triangle {t:?} is not counter-clockwise from above"
            );
            for y in a[1].min(b[1]).min(c[1])..=a[1].max(b[1]).max(c[1]) {
                for x in a[0].min(b[0]).min(c[0])..=a[0].max(b[0]).max(c[0]) {
                    let q = [x, y];
                    let (wa, wb, wc) = (orient(b, c, q), orient(c, a, q), orient(a, b, q));
                    if wa < 0 || wb < 0 || wc < 0 {
                        continue;
                    }
                    let z = (wa as f64 * f64::from(p[0][2])
                        + wb as f64 * f64::from(p[1][2])
                        + wc as f64 * f64::from(p[2][2]))
                        / area as f64;
                    let h = f64::from(hills(region, x as u32, y as u32, amp));
                    worst = worst.max((h - z).abs());
                    covered.insert(q);
                }
            }
        }
    }
    (worst, covered.len())
}

fn glb_bytes(dir: &Path) -> Vec<u8> {
    std::fs::read(dir.join("isle.glb")).unwrap()
}

fn manifest_triangles(m: &ExportManifest) -> u64 {
    let f = m
        .files
        .iter()
        .find(|f| f.path.ends_with(".glb") || f.path.ends_with(".obj"))
        .unwrap();
    f.meta["triangles"].as_u64().unwrap()
}

// ---- tests ----

#[test]
fn every_grid_point_is_within_the_maximum_error() {
    let dir = tempfile::tempdir().unwrap();
    let case = MeshCase::default();
    build(&graph(case), RES, TILE, 2, dir.path());
    let parts = read_parts(&glb_bytes(dir.path()));
    let region = build_region(RES);
    let (worst, covered) = rasterised_error(&region, &parts, case.amp);
    assert_eq!(
        covered,
        (RES * RES) as usize,
        "every grid point lies on the mesh"
    );
    assert!(worst <= case.max_error + F32_SLACK_M, "worst error {worst}");
    let triangles: usize = parts.iter().map(|p| p.triangles.len()).sum();
    assert!(
        triangles < 2 * (RES as usize - 1).pow(2) / 4,
        "{triangles} triangles is not adaptive"
    );
}

#[test]
fn the_glb_container_and_the_gltf_reader_agree() {
    let dir = tempfile::tempdir().unwrap();
    let m = build(&graph(MeshCase::default()), RES, TILE, 2, dir.path());
    let bytes = glb_bytes(dir.path());
    let chunks = read_glb_container(&bytes);
    assert_eq!(chunks.json["asset"]["version"], "2.0");
    assert_eq!(
        chunks.json["buffers"][0]["byteLength"].as_u64().unwrap() as usize,
        chunks.bin.len()
    );
    let parts = read_parts(&bytes);
    assert_eq!(parts.len(), 9, "one primitive per mesh tile (3 x 3)");
    let triangles: u64 = parts.iter().map(|p| p.triangles.len() as u64).sum();
    assert_eq!(manifest_triangles(&m), triangles);
    for p in &parts {
        assert!(p.normals.iter().all(|n| {
            let len = n
                .iter()
                .map(|v| f64::from(*v) * f64::from(*v))
                .sum::<f64>()
                .sqrt();
            (len - 1.0).abs() < 1e-5 && n[2] > 0.0
        }));
        assert!(p.uvs.iter().flatten().all(|v| (0.0..=1.0).contains(v)));
    }
}

#[test]
fn threads_one_and_four_write_the_same_bytes() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let g = graph(MeshCase {
        textured: true,
        ..MeshCase::default()
    });
    build(&g, RES, TILE, 1, a.path());
    build(&g, RES, TILE, 4, b.path());
    assert_eq!(glb_bytes(a.path()), glb_bytes(b.path()));
}

#[test]
fn neighbouring_tiles_share_their_border_vertices_exactly() {
    let dir = tempfile::tempdir().unwrap();
    build(&graph(MeshCase::default()), RES, TILE, 2, dir.path());
    let parts = read_parts(&glb_bytes(dir.path()));
    let region = build_region(RES);
    let mut shared_lines = 0;
    for a in &parts {
        for b in &parts {
            for axis in 0..2 {
                if let Some(line) = shared_line(&region, a, b, axis) {
                    assert_eq!(
                        border_vertices(&region, a, axis, line),
                        border_vertices(&region, b, axis, line)
                    );
                    assert_eq!(
                        border_edges(&region, a, axis, line),
                        border_edges(&region, b, axis, line)
                    );
                    shared_lines += 1;
                }
            }
        }
    }
    assert_eq!(shared_lines, 2 * 3 * 2, "2 inner lines of 3 tiles each way");
}

/// Grid bounds `[min, max]` of a part along `axis`.
fn bounds(region: &Region, p: &Part, axis: usize) -> [i64; 2] {
    let v: Vec<i64> = p
        .positions
        .iter()
        .map(|&q| grid_point(region, q)[axis])
        .collect();
    [*v.iter().min().unwrap(), *v.iter().max().unwrap()]
}

/// The grid line along `axis` that `a` ends on and `b` starts on, when the parts are neighbours
/// (same span on the other axis).
fn shared_line(region: &Region, a: &Part, b: &Part, axis: usize) -> Option<i64> {
    let other = 1 - axis;
    let (ba, bb) = (bounds(region, a, axis), bounds(region, b, axis));
    (ba[1] == bb[0] && bounds(region, a, other) == bounds(region, b, other)).then_some(ba[1])
}

/// Every attribute of the vertices of `p` on grid line `line` along `axis`, as bits.
fn border_vertices(region: &Region, p: &Part, axis: usize, line: i64) -> BTreeSet<Vec<u32>> {
    (0..p.positions.len())
        .filter(|&i| grid_point(region, p.positions[i])[axis] == line)
        .map(|i| {
            let mut bits: Vec<u32> = p.positions[i].iter().map(|v| v.to_bits()).collect();
            bits.extend(p.normals[i].iter().map(|v| v.to_bits()));
            bits.extend(p.uvs[i].iter().map(|v| v.to_bits()));
            bits
        })
        .collect()
}

/// Triangle edges of `p` lying on grid line `line` along `axis`, as sorted grid point pairs.
fn border_edges(region: &Region, p: &Part, axis: usize, line: i64) -> BTreeSet<[[i64; 2]; 2]> {
    let mut edges = BTreeSet::new();
    for t in &p.triangles {
        let g = t.map(|i| grid_point(region, p.positions[i as usize]));
        for k in 0..3 {
            let (u, v) = (g[k], g[(k + 1) % 3]);
            if u[axis] == line && v[axis] == line {
                edges.insert(if u < v { [u, v] } else { [v, u] });
            }
        }
    }
    edges
}

#[test]
fn a_flat_plane_gives_two_triangles_per_tile() {
    let dir = tempfile::tempdir().unwrap();
    let m = build(
        &graph(MeshCase {
            amp: 0.0,
            max_error: 0.0,
            ..MeshCase::default()
        }),
        RES,
        TILE,
        2,
        dir.path(),
    );
    let parts = read_parts(&glb_bytes(dir.path()));
    assert_eq!(parts.len(), 9);
    assert!(
        parts
            .iter()
            .all(|p| p.triangles.len() == 2 && p.positions.len() == 4)
    );
    assert_eq!(manifest_triangles(&m), 18);
}

#[test]
fn the_triangle_budget_is_kept_and_the_error_reached_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let m = build(
        &graph(MeshCase {
            max_error: 0.0,
            max_triangles: 800,
            ..MeshCase::default()
        }),
        RES,
        TILE,
        2,
        dir.path(),
    );
    let triangles = manifest_triangles(&m);
    assert!((700..=800).contains(&triangles), "{triangles}");
    let f = m.files.iter().find(|f| f.path == "isle.glb").unwrap();
    let measured = f.meta["measured_error"].as_f64().unwrap();
    let parts = read_parts(&glb_bytes(dir.path()));
    let (worst, _) = rasterised_error(&build_region(RES), &parts, MeshCase::default().amp);
    assert!(
        measured > 0.0 && (worst - measured).abs() <= F32_SLACK_M,
        "{worst} vs {measured}"
    );
}

#[test]
fn a_textured_obj_comes_with_its_material_and_image() {
    let dir = tempfile::tempdir().unwrap();
    let m = build(
        &graph(MeshCase {
            format: "obj",
            textured: true,
            ..MeshCase::default()
        }),
        RES,
        TILE,
        2,
        dir.path(),
    );
    let names: BTreeSet<&str> = m.files.iter().map(|f| f.path.as_str()).collect();
    assert!(
        names.is_superset(&BTreeSet::from(["isle.obj", "isle.mtl", "isle_color.png"])),
        "{names:?}"
    );
    let mtl = std::fs::read_to_string(dir.path().join("isle.mtl")).unwrap();
    assert!(mtl.contains("map_Kd isle_color.png"), "{mtl}");
    let obj = std::fs::read(dir.path().join("isle.obj")).unwrap();
    assert!(obj.starts_with(b"# Terrane adaptive mesh"));
    let mesh = decode_obj(&obj).unwrap();
    assert_eq!(mesh.triangles.len() as u64, manifest_triangles(&m));
    let png = image::open(dir.path().join("isle_color.png")).unwrap();
    assert_eq!((png.width(), png.height()), (RES, RES));
}

#[test]
fn a_textured_glb_embeds_the_colour() {
    let dir = tempfile::tempdir().unwrap();
    build(
        &graph(MeshCase {
            textured: true,
            ..MeshCase::default()
        }),
        RES,
        TILE,
        2,
        dir.path(),
    );
    let g = gltf::Gltf::from_slice(&glb_bytes(dir.path())).unwrap();
    let material = g.document.materials().next().unwrap();
    let tex = material
        .pbr_metallic_roughness()
        .base_color_texture()
        .unwrap();
    assert!(matches!(
        tex.texture().source().source(),
        gltf::image::Source::View {
            mime_type: "image/png",
            ..
        }
    ));
}

// ---- measurements for the docs (ignored) ----

/// Prints triangle counts, times and file sizes of rough hills at `res` for a few errors.
fn measure(res: u32, tile: u32) {
    for max_error in [8.0, 2.0, 0.5] {
        let dir = tempfile::tempdir().unwrap();
        let case = MeshCase {
            detail: 20.0,
            max_error,
            max_triangles: 50_000_000,
            ..MeshCase::default()
        };
        let t0 = Instant::now();
        let m = build(&graph(case), res, tile, 4, dir.path());
        let secs = t0.elapsed().as_secs_f64();
        let bytes = std::fs::metadata(dir.path().join("isle.glb"))
            .unwrap()
            .len();
        println!(
            "res {res} tile {tile} max_error {max_error} m: {} triangles ({:.2} % of the grid's), \
             {secs:.1} s build and export, {:.1} MB",
            manifest_triangles(&m),
            100.0 * manifest_triangles(&m) as f64 / (2.0 * f64::from(res - 1) * f64::from(res - 1)),
            bytes as f64 / 1e6
        );
    }
}

#[test]
#[ignore = "measurement for the docs; run with --ignored --nocapture"]
fn triangle_counts_at_1024_and_2048() {
    measure(1024, 512);
    measure(2048, 1024);
}

#[test]
#[ignore = "measurement for the docs; run alone under flock /tmp/terrane-bigeval.lock"]
fn triangle_counts_at_4096() {
    measure(4096, 1024);
}
