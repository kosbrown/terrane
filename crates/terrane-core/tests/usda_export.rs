//! USD scene export (HL25) through the build driver, the `.usda` file read back.
//!
//! Stand-in nodes write known heights, a colour, a point set and two curves; the Output writes
//! the USD scene layout. A small reader of the written USD text subset (the grammar of the
//! OpenUSD "usda" format as far as the writer uses it: stage metadata, `def` prims with
//! metadata, attributes with array, tuple, number, string, asset and path values, relationships)
//! parses the file back; the tests check the prims and their attributes, compare the terrain
//! with the GLB the Adaptive mesh layout writes for the same graph (vertex and triangle counts,
//! positions), and run `usdcat` on the file when it is installed (it is not on the build machine
//! of M4; python3 has no `pxr` module there either).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::DVec2;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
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
use terrane_core::node::Node;
use terrane_core::ops::fmath::{cos64, sin64};
use terrane_core::params::{ParamKind, ParamSpec, ParamValue};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::points::{Point, PointSet};
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, Locality, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

const GB: u64 = 1 << 30;
/// Build size in pixels and store tile size: 3 x 3 mesh tiles (the 1 px remainder joins the
/// last tile).
const RES: u32 = 97;
const TILE: u32 = 32;
/// Points the stand-in scatter writes (a 5 x 4 lattice).
const SCATTER_COLUMNS: usize = 5;
const SCATTER_ROWS: usize = 4;
/// Width of the stand-in road's knots (metres).
const ROAD_WIDTH_M: f32 = 6.0;

// ---- stand-in nodes ----

static HILLS: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("t.hills", "Hills", "t")
};
/// Smooth hills, 0 to about 500 m.
struct Hills;
impl Node for Hills {
    fn spec(&self) -> &'static NodeSpec {
        &HILLS
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(i64::from(x), i64::from(y));
            (120.0 * (sin64(p.x / 1500.0) + 0.7 * cos64(p.y / 2100.0) + 2.1)) as f32
        });
        ctx.set("height", f);
        Ok(())
    }
}

static TINT: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
    ..NodeSpec::new("t.tint", "Tint", "t")
};
/// A flat colour.
struct Tint;
impl Node for Tint {
    fn spec(&self) -> &'static NodeSpec {
        &TINT
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let f = Field::from_fn(FieldKind::Color, ctx.region(), |_, _, c| match c {
            0 => 0.4,
            1 => 0.6,
            2 => 0.2,
            _ => 1.0,
        });
        ctx.set("color", f);
        Ok(())
    }
}

static SCATTER: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("points", "Points", PortKind::Points)],
    ..NodeSpec::new("t.scatter", "Trees", "t")
};
/// A lattice of points over the default world (16 384 m), scale growing with the index.
struct Scatter;
impl Node for Scatter {
    fn spec(&self) -> &'static NodeSpec {
        &SCATTER
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let mut set = PointSet::default();
        for j in 0..SCATTER_ROWS {
            for i in 0..SCATTER_COLUMNS {
                let mut p = Point::at([1000.0 + 3000.0 * i as f64, 2000.0 + 4000.0 * j as f64]);
                p.z = 50.0;
                p.scale = 1.0 + set.len() as f32 * 0.25;
                p.class = (i % 3) as u16;
                set.push(p);
            }
        }
        ctx.set("points", Arc::new(set));
        Ok(())
    }
}

static ROAD: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("path", "Path", PortKind::Path)],
    locality: Locality::Vector,
    ..NodeSpec::new("t.road", "Road", "t")
};
/// Two polylines: a road across the world and a short spur.
struct Road;
impl Node for Road {
    fn spec(&self) -> &'static NodeSpec {
        &ROAD
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let curve = |pts: &[[f64; 2]]| PathCurve {
            knots: pts
                .iter()
                .map(|&[x, y]| Knot {
                    width: ROAD_WIDTH_M,
                    ..Knot::at(DVec2::new(x, y))
                })
                .collect(),
            closed: false,
            kind: CurveKind::Polyline,
        };
        let set = PathSet {
            paths: vec![
                curve(&[[500.0, 500.0], [8000.0, 6000.0], [15000.0, 15500.0]]),
                curve(&[[8000.0, 6000.0], [9000.0, 1000.0]]),
            ],
        };
        ctx.set("path", set);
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
    choice("format", &[("png", "P"), ("glb", "G")], "png"),
    choice("depth", &[("u8", "8"), ("u16", "16")], "u16"),
    choice(
        "layout",
        &[("usd_scene", "U"), ("adaptive_mesh", "A")],
        "usd_scene",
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
    ParamSpec::float("mesh_error", "Max Error", 0.0, 10000.0, 2.0),
    ParamSpec::new(
        "mesh_triangles",
        "Max Triangles",
        ParamKind::Int {
            min: 2,
            max: 50_000_000,
            default: 1_000_000,
        },
    ),
    choice("usd_up_axis", &[("z", "Z"), ("y", "Y")], "z"),
];
static OUT: NodeSpec = NodeSpec {
    tags: &["output"],
    params: OUT_PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height).optional(),
        InputSpec::new("color", "Color", PortKind::Color).optional(),
        InputSpec::new("points", "Points", PortKind::Points).optional(),
        InputSpec::new("curves", "Curves", PortKind::Path).variadic(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("color", "Color", PortKind::Color),
        OutputSpec::new("points", "Points", PortKind::Points),
    ],
    ..NodeSpec::new("t.output", "Output", "t")
};
/// A stand-in of `basic.output`: passes Height, Color and Points through.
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
        if ctx.wants("points") {
            let p = ctx.points("points").cloned().unwrap_or_default();
            ctx.set("points", Arc::new(p));
        }
        Ok(())
    }
}

// ---- rig ----

fn executor() -> ParallelExecutor {
    let mut reg = Registry::new();
    reg.add(Hills);
    reg.add(Tint);
    reg.add(Scatter);
    reg.add(Road);
    reg.add(Out);
    assert!(reg.problems().is_empty(), "{:?}", reg.problems());
    ParallelExecutor::new(Arc::new(Engine::new(Arc::new(reg), Budget::new(GB))))
}

/// What a test graph wires into the Output.
#[derive(Clone, Copy)]
struct SceneCase {
    layout: &'static str,
    format: &'static str,
    up_axis: &'static str,
    textured: bool,
    points: bool,
    /// Wire the road into Curves twice (two slots), to check unique prim names.
    curves: usize,
}

impl Default for SceneCase {
    fn default() -> Self {
        Self {
            layout: "usd_scene",
            format: "png",
            up_axis: "z",
            textured: true,
            points: true,
            curves: 2,
        }
    }
}

fn graph(case: SceneCase) -> GraphDoc {
    let mut g = GraphDoc::new();
    let hills = g.add_node(NodeDoc::new("t.hills"));
    let mut out = NodeDoc::new("t.output");
    out.params.set("name", ParamValue::Text("isle".into()));
    out.params
        .set("layout", ParamValue::Enum(case.layout.into()));
    out.params
        .set("format", ParamValue::Enum(case.format.into()));
    out.params
        .set("usd_up_axis", ParamValue::Enum(case.up_axis.into()));
    let out = g.add_node(out);
    wire(&mut g, (hills, "height"), (out, "height"), 0);
    if case.textured {
        let tint = g.add_node(NodeDoc::new("t.tint"));
        wire(&mut g, (tint, "color"), (out, "color"), 0);
    }
    if case.points {
        let scatter = g.add_node(NodeDoc::new("t.scatter"));
        wire(&mut g, (scatter, "points"), (out, "points"), 0);
    }
    for slot in 0..case.curves {
        let road = g.add_node(NodeDoc::new("t.road"));
        wire(&mut g, (road, "path"), (out, "curves"), slot as u32);
    }
    g
}

fn wire(g: &mut GraphDoc, from: (NodeId, &str), to: (NodeId, &str), slot: u32) {
    g.connect(Edge {
        from: PortRef::new(from.0, from.1),
        to: PortRef::new(to.0, to.1),
        slot,
    })
    .unwrap();
}

/// Builds `g` at [`RES`] with store tiles of [`TILE`] and `threads` threads into `dir`.
fn build(g: &GraphDoc, threads: u32, dir: &Path) -> ExportManifest {
    let ex = executor();
    let snap = GraphSnapshot::new(g.clone(), 1);
    let profile = BuildProfile {
        tile: TILE,
        ..BuildProfile::new("test", RES, RES)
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

fn file_meta<'m>(m: &'m ExportManifest, ext: &str) -> &'m BTreeMap<String, serde_json::Value> {
    &m.files.iter().find(|f| f.path.ends_with(ext)).unwrap().meta
}

// ---- a small reader of the written USD text subset ----

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Num(f64),
    Str(String),
    Asset(String),
    Path(String),
    Ident(String),
    Tuple(Vec<Value>),
    Array(Vec<Value>),
}

impl Value {
    fn num(&self) -> f64 {
        match self {
            Value::Num(v) => *v,
            v => panic!("not a number: {v:?}"),
        }
    }
    fn items(&self) -> &[Value] {
        match self {
            Value::Array(v) | Value::Tuple(v) => v,
            v => panic!("not an array: {v:?}"),
        }
    }
    fn vec3(&self) -> [f64; 3] {
        let t = self.items();
        assert_eq!(t.len(), 3);
        [t[0].num(), t[1].num(), t[2].num()]
    }
    fn text(&self) -> &str {
        match self {
            Value::Str(s) | Value::Asset(s) | Value::Path(s) | Value::Ident(s) => s,
            v => panic!("not text: {v:?}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Word(String),
    Str(String),
    Asset(String),
    Path(String),
    Num(f64),
    P(char),
}

fn tokenize(src: &str) -> Vec<Tok> {
    let body = src
        .strip_prefix("#usda 1.0\n")
        .expect("the file starts with `#usda 1.0`");
    let cs: Vec<char> = body.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    let until = |i: usize, end: char| -> usize {
        (i..cs.len())
            .find(|&j| cs[j] == end)
            .expect("closed delimiter")
    };
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '#' {
            panic!("the writer writes no comments");
        } else if "()[]{}=,".contains(c) {
            toks.push(Tok::P(c));
            i += 1;
        } else if c == '"' {
            let e = until(i + 1, '"');
            toks.push(Tok::Str(cs[i + 1..e].iter().collect()));
            i = e + 1;
        } else if c == '@' {
            let e = until(i + 1, '@');
            toks.push(Tok::Asset(cs[i + 1..e].iter().collect()));
            i = e + 1;
        } else if c == '<' {
            let e = until(i + 1, '>');
            toks.push(Tok::Path(cs[i + 1..e].iter().collect()));
            i = e + 1;
        } else if c == '-' || c.is_ascii_digit() {
            let e = (i + 1..cs.len())
                .find(|&j| !(cs[j].is_ascii_digit() || ".eE-+".contains(cs[j])))
                .unwrap_or(cs.len());
            let s: String = cs[i..e].iter().collect();
            toks.push(Tok::Num(s.parse().unwrap_or_else(|_| panic!("number {s}"))));
            i = e;
        } else if c.is_ascii_alphabetic() || c == '_' {
            let e = (i + 1..cs.len())
                .find(|&j| !(cs[j].is_ascii_alphanumeric() || "_:.".contains(cs[j])))
                .unwrap_or(cs.len());
            toks.push(Tok::Word(cs[i..e].iter().collect()));
            i = e;
        } else {
            panic!("unexpected character {c:?}");
        }
    }
    toks
}

/// One attribute or relationship: its type (with `[]` for arrays), value and metadata.
#[derive(Clone, Debug)]
struct Attr {
    ty: String,
    value: Option<Value>,
    meta: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Default)]
struct Prim {
    ty: String,
    meta: BTreeMap<String, Value>,
    attrs: BTreeMap<String, Attr>,
    children: Vec<(String, Prim)>,
}

impl Prim {
    fn attr(&self, name: &str) -> &Value {
        self.attrs
            .get(name)
            .and_then(|a| a.value.as_ref())
            .unwrap_or_else(|| panic!("attribute {name} of a {} prim", self.ty))
    }
    fn child(&self, name: &str) -> &Prim {
        self.children
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, p)| p)
            .unwrap_or_else(|| panic!("child {name}"))
    }
}

struct Stage {
    meta: BTreeMap<String, Value>,
    prims: Vec<(String, Prim)>,
}

struct Parser {
    toks: Vec<Tok>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at)
    }
    fn next(&mut self) -> Tok {
        let t = self.toks[self.at].clone();
        self.at += 1;
        t
    }
    fn expect(&mut self, c: char) {
        assert_eq!(self.next(), Tok::P(c), "at token {}", self.at);
    }
    fn word(&mut self) -> String {
        match self.next() {
            Tok::Word(w) => w,
            t => panic!("expected a word, got {t:?}"),
        }
    }
    fn is(&self, c: char) -> bool {
        self.peek() == Some(&Tok::P(c))
    }

    fn stage(&mut self) -> Stage {
        let meta = self.meta();
        let mut prims = Vec::new();
        while self.peek().is_some() {
            prims.push(self.prim());
        }
        Stage { meta, prims }
    }

    /// `( key = value ... )`, `prepend key = value` allowed; empty when there is none.
    fn meta(&mut self) -> BTreeMap<String, Value> {
        let mut m = BTreeMap::new();
        if !self.is('(') {
            return m;
        }
        self.expect('(');
        while !self.is(')') {
            let mut key = self.word();
            if key == "prepend" {
                key = self.word();
            }
            self.expect('=');
            m.insert(key, self.value());
        }
        self.expect(')');
        m
    }

    fn value(&mut self) -> Value {
        match self.next() {
            Tok::Num(v) => Value::Num(v),
            Tok::Str(s) => Value::Str(s),
            Tok::Asset(s) => Value::Asset(s),
            Tok::Path(s) => Value::Path(s),
            Tok::Word(w) => Value::Ident(w),
            Tok::P(open @ ('(' | '[')) => {
                let close = if open == '(' { ')' } else { ']' };
                let mut items = Vec::new();
                while !self.is(close) {
                    items.push(self.value());
                    if self.is(',') {
                        self.next();
                    }
                }
                self.next();
                if open == '(' {
                    Value::Tuple(items)
                } else {
                    Value::Array(items)
                }
            }
            t => panic!("unexpected {t:?}"),
        }
    }

    /// `def Type "name" (meta) { items }`.
    fn prim(&mut self) -> (String, Prim) {
        assert_eq!(self.word(), "def");
        let ty = self.word();
        let name = match self.next() {
            Tok::Str(s) => s,
            t => panic!("prim name, got {t:?}"),
        };
        let mut prim = Prim {
            ty,
            meta: self.meta(),
            ..Prim::default()
        };
        self.expect('{');
        while !self.is('}') {
            if self.peek() == Some(&Tok::Word("def".into())) {
                prim.children.push(self.prim());
            } else {
                let (name, attr) = self.attr();
                assert!(
                    prim.attrs.insert(name.clone(), attr).is_none(),
                    "{name} twice"
                );
            }
        }
        self.expect('}');
        (name, prim)
    }

    /// `[uniform] type[[]] name [= value] [(meta)]`, or `rel name = <path>`.
    fn attr(&mut self) -> (String, Attr) {
        let mut ty = self.word();
        if ty == "uniform" {
            ty = self.word();
        }
        if self.is('[') {
            self.expect('[');
            self.expect(']');
            ty.push_str("[]");
        }
        let name = self.word();
        let value = self.is('=').then(|| {
            self.next();
            self.value()
        });
        let meta = self.meta();
        (name, Attr { ty, value, meta })
    }
}

fn read_stage(path: &Path) -> Stage {
    let text = std::fs::read_to_string(path).unwrap();
    let mut p = Parser {
        toks: tokenize(&text),
        at: 0,
    };
    p.stage()
}

/// Checks one Mesh prim and returns its points.
fn check_mesh(name: &str, m: &Prim) -> Vec<[f64; 3]> {
    assert_eq!(m.ty, "Mesh", "{name}");
    let points: Vec<[f64; 3]> = m.attr("points").items().iter().map(Value::vec3).collect();
    let counts = m.attr("faceVertexCounts").items();
    let indices = m.attr("faceVertexIndices").items();
    assert!(counts.iter().all(|c| c.num() == 3.0), "triangles only");
    assert_eq!(indices.len(), 3 * counts.len());
    assert!(indices.iter().all(|i| (i.num() as usize) < points.len()));
    assert_eq!(m.attr("normals").items().len(), points.len());
    assert_eq!(m.attrs["normals"].meta["interpolation"].text(), "vertex");
    assert_eq!(m.attr("primvars:st").items().len(), points.len());
    assert_eq!(m.attrs["points"].ty, "point3f[]");
    assert_eq!(m.meta["apiSchemas"].items()[0].text(), "MaterialBindingAPI");
    assert_eq!(
        m.attr("material:binding").text(),
        "/World/Looks/TerrainMaterial"
    );
    assert_eq!(m.attr("subdivisionScheme").text(), "none");
    check_extent(m, &points, |_| 0.0);
    points
}

/// The extent is the bounding box of the points (as f32), each grown by its half width
/// `half_width(i)` (UsdGeom computes the extent of Points and BasisCurves with their widths).
fn check_extent(p: &Prim, points: &[[f64; 3]], half_width: impl Fn(usize) -> f32) {
    let e = p.attr("extent").items();
    let (lo, hi) = (e[0].vec3(), e[1].vec3());
    for a in 0..3 {
        let grown = |sign: f32| -> Vec<f64> {
            points
                .iter()
                .enumerate()
                .map(|(i, q)| f64::from(q[a] as f32 + sign * half_width(i)))
                .collect()
        };
        let min = grown(-1.0).into_iter().fold(f64::INFINITY, f64::min);
        let max = grown(1.0).into_iter().fold(f64::NEG_INFINITY, f64::max);
        let f = |v: f64| v as f32;
        assert_eq!((f(lo[a]), f(hi[a])), (f(min), f(max)), "axis {a}");
    }
}

/// The terrain meshes of a stage: (name, points, triangles).
fn terrain(stage: &Stage) -> Vec<(String, Vec<[f64; 3]>, usize)> {
    let world = &stage.prims[0].1;
    world
        .child("Terrain")
        .children
        .iter()
        .map(|(n, m)| {
            (
                n.clone(),
                check_mesh(n, m),
                m.attr("faceVertexCounts").items().len(),
            )
        })
        .collect()
}

// ---- tests ----

#[test]
fn the_written_stage_parses_and_holds_every_prim() {
    let dir = tempfile::tempdir().unwrap();
    let m = build(&graph(SceneCase::default()), 2, dir.path());
    let stage = read_stage(&dir.path().join("isle.usda"));
    assert_eq!(stage.meta["defaultPrim"].text(), "World");
    assert_eq!(stage.meta["upAxis"].text(), "Z");
    assert_eq!(stage.meta["metersPerUnit"].num(), 1.0);
    assert_eq!(stage.prims.len(), 1);
    let (name, world) = &stage.prims[0];
    assert_eq!((name.as_str(), world.ty.as_str()), ("World", "Xform"));
    assert_eq!(world.meta["kind"].text(), "assembly");
    let world_rect = WorldInfo::default().rect;
    assert_eq!(
        world.attr("xformOp:translate").vec3(),
        [world_rect.min.x, world_rect.min.y, 0.0]
    );
    let names: Vec<&str> = world.children.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["Terrain", "Looks", "Points", "Curves"]);

    let meshes = terrain(&stage);
    assert_eq!(meshes.len(), 9, "one Mesh per mesh tile (3 x 3)");
    let vertices: usize = meshes.iter().map(|(_, p, _)| p.len()).sum();
    let triangles: usize = meshes.iter().map(|(_, _, t)| t).sum();
    let meta = file_meta(&m, ".usda");
    assert_eq!(meta["vertices"].as_u64().unwrap() as usize, vertices);
    assert_eq!(meta["triangles"].as_u64().unwrap() as usize, triangles);
    assert_eq!(meta["meshes"].as_u64().unwrap(), 9);

    let material = world.child("Looks").child("TerrainMaterial");
    assert_eq!(material.ty, "Material");
    let tex = material.child("ColorTexture");
    assert_eq!(tex.attr("info:id").text(), "UsdUVTexture");
    assert_eq!(tex.attr("inputs:file").text(), "./isle_color.png");
    assert!(dir.path().join("isle_color.png").is_file());
    assert!(m.files.iter().any(|f| f.path == "isle_color.png"));

    let trees = world.child("Points").child("Trees");
    assert_eq!(trees.ty, "Points");
    let n = SCATTER_COLUMNS * SCATTER_ROWS;
    let points: Vec<[f64; 3]> = trees
        .attr("points")
        .items()
        .iter()
        .map(Value::vec3)
        .collect();
    assert_eq!(points.len(), n);
    assert_eq!(trees.attr("ids").items().len(), n);
    assert_eq!(trees.attrs["ids"].ty, "int64[]");
    assert_eq!(
        trees.attr("widths").items()[4].num(),
        2.0,
        "scale 1 + 4 x 0.25"
    );
    assert_eq!(trees.attr("primvars:terrane:class").items().len(), n);
    assert_eq!(
        points[0],
        [1000.0 - world_rect.min.x, 2000.0 - world_rect.min.y, 50.0]
    );
    let widths: Vec<f32> = trees
        .attr("widths")
        .items()
        .iter()
        .map(|w| w.num() as f32)
        .collect();
    check_extent(trees, &points, |i| 0.5 * widths[i]);
    assert_eq!(meta["points"].as_u64().unwrap() as usize, n);

    let curves = world.child("Curves");
    let names: Vec<&str> = curves.children.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        ["Road", "Road_1"],
        "one prim per Curves slot, unique names"
    );
    for (_, c) in &curves.children {
        assert_eq!(c.ty, "BasisCurves");
        assert_eq!(c.attr("type").text(), "linear");
        let counts: Vec<usize> = c
            .attr("curveVertexCounts")
            .items()
            .iter()
            .map(|v| v.num() as usize)
            .collect();
        assert_eq!(counts, [3, 2]);
        let pts: Vec<[f64; 3]> = c.attr("points").items().iter().map(Value::vec3).collect();
        assert_eq!(pts.len(), 5);
        assert!(pts.iter().all(|p| p[2] > 0.0), "laid on the hills");
        let widths = c.attr("widths").items();
        assert_eq!(widths.len(), 2);
        assert_eq!(widths[0].num(), f64::from(ROAD_WIDTH_M));
        assert_eq!(c.attrs["widths"].meta["interpolation"].text(), "uniform");
        check_extent(c, &pts, |_| 0.5 * ROAD_WIDTH_M);
    }
    assert_eq!(meta["curves"].as_u64().unwrap(), 4);
    usdcat_reads(&dir.path().join("isle.usda"));
}

#[test]
fn the_terrain_round_trips_against_the_glb_mesh_exporter() {
    let usd_dir = tempfile::tempdir().unwrap();
    let case = SceneCase {
        up_axis: "y",
        ..SceneCase::default()
    };
    build(&graph(case), 2, usd_dir.path());
    let glb_dir = tempfile::tempdir().unwrap();
    let glb = SceneCase {
        layout: "adaptive_mesh",
        format: "glb",
        points: false,
        curves: 0,
        ..case
    };
    let m = build(&graph(glb), 2, glb_dir.path());
    let stage = read_stage(&usd_dir.path().join("isle.usda"));
    assert_eq!(stage.meta["upAxis"].text(), "Y");
    let meshes = terrain(&stage);
    let glb_meta = file_meta(&m, ".glb");
    let vertices: usize = meshes.iter().map(|(_, p, _)| p.len()).sum();
    let triangles: usize = meshes.iter().map(|(_, _, t)| t).sum();
    assert_eq!(glb_meta["vertices"].as_u64().unwrap() as usize, vertices);
    assert_eq!(glb_meta["triangles"].as_u64().unwrap() as usize, triangles);

    // Both write y-up as (x, z, -y): the positions agree to the bit (as f32).
    let bytes = std::fs::read(glb_dir.path().join("isle.glb")).unwrap();
    let g = gltf::Gltf::from_slice(&bytes).unwrap();
    let buffers = gltf::import_buffers(&g.document, None, g.blob.clone()).unwrap();
    let prims: Vec<Vec<[f32; 3]>> = g
        .document
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .map(|p| {
            p.reader(|b| Some(&buffers[b.index()]))
                .read_positions()
                .unwrap()
                .collect()
        })
        .collect();
    assert_eq!(prims.len(), meshes.len());
    for (glb_points, (_, usd_points, _)) in prims.iter().zip(&meshes) {
        let usd_f32: Vec<[f32; 3]> = usd_points.iter().map(|p| p.map(|v| v as f32)).collect();
        assert_eq!(glb_points, &usd_f32);
    }
    let world = WorldInfo::default().rect;
    assert_eq!(
        stage.prims[0].1.attr("xformOp:translate").vec3(),
        [world.min.x, 0.0, -world.min.y]
    );
}

#[test]
fn threads_one_and_four_write_the_same_bytes() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    build(&graph(SceneCase::default()), 1, a.path());
    build(&graph(SceneCase::default()), 4, b.path());
    let read = |d: &Path| std::fs::read(d.join("isle.usda")).unwrap();
    assert_eq!(read(a.path()), read(b.path()));
}

#[test]
fn a_bare_scene_has_terrain_and_a_grey_material_only() {
    let dir = tempfile::tempdir().unwrap();
    let case = SceneCase {
        textured: false,
        points: false,
        curves: 0,
        ..SceneCase::default()
    };
    let m = build(&graph(case), 2, dir.path());
    let stage = read_stage(&dir.path().join("isle.usda"));
    let world = &stage.prims[0].1;
    let names: Vec<&str> = world.children.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["Terrain", "Looks"]);
    let surface = world
        .child("Looks")
        .child("TerrainMaterial")
        .child("Surface");
    assert_eq!(surface.attr("info:id").text(), "UsdPreviewSurface");
    assert_eq!(surface.attr("inputs:diffuseColor").vec3(), [0.5, 0.5, 0.5]);
    assert_eq!(m.files.len(), 1, "no texture file");
    assert_eq!(m.files[0].format, "usda");
}

/// Runs `usdcat --loadOnly` on the file when OpenUSD's tools are installed (optional check of
/// the definition of done; skipped, with a note, when they are not).
fn usdcat_reads(path: &Path) {
    match std::process::Command::new("usdcat")
        .arg("--loadOnly")
        .arg(path)
        .output()
    {
        Ok(out) => assert!(
            out.status.success(),
            "usdcat: {}",
            String::from_utf8_lossy(&out.stderr)
        ),
        Err(_) => eprintln!("usdcat is not installed; the OpenUSD reader check was skipped"),
    }
}
