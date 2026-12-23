//! HL18 definition of done: the Output-adjust group through the real evaluator. An all-default
//! group keeps the node's bits and cache key, the group follows its formula, a tiled request
//! gives the same bits as a direct one, nodes without the flag ignore it, the mask blend runs
//! after it, and a changed group changes the cache key.
//!
//! Owner: HL18. Run: `cargo test -p terrane-core --test output_adjust`.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::{Data, PortKind};
use terrane_core::error::NodeError;
use terrane_core::eval::adjust::{self, Adjust, CLAMP, GAIN, GAMMA, INVERT, MIX, PARAMS};
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::mask_blend::STRENGTH_PARAM;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::tiled::{TiledOpts, evaluate_tiled};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::Node;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, Locality, NodeSpec, OutputSpec};

/// Budget of the test engines.
const BUDGET_BYTES: u64 = 2 << 30;
/// Period of the source pattern in height units; inside the default world range 0..4096 m.
const PATTERN_PERIOD_M: i64 = 4000;

// ---- test nodes ------------------------------------------------------------------------------

static SOURCE: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("t.source", "Source", "t")
};
/// Pointwise source: a varied pattern of heights from the world pixel indices.
struct Source;
impl Node for Source {
    fn spec(&self) -> &'static NodeSpec {
        &SOURCE
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let [ox, oy] = ctx.world_px();
        let f = Field::from_fn(FieldKind::Height, ctx.region(), |x, y, _| {
            let (ix, iy) = (ox + x as i64, oy + y as i64);
            (ix * 7919 + iy * 104_729).rem_euclid(PATTERN_PERIOD_M) as f32
        });
        ctx.set("height", f);
        Ok(())
    }
}

static FLAT: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    output_adjust: false,
    ..NodeSpec::new("t.flat_source", "Flat Source", "t")
};
/// The same source with the group turned off (like a volume-rule node).
struct Flat;
impl Node for Flat {
    fn spec(&self) -> &'static NodeSpec {
        &FLAT
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        Source.eval(ctx)
    }
}

static SMOOTH: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("a", "A", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Halo,
    maskable: true,
    primary: Some(("a", "height")),
    ..NodeSpec::new("t.smooth", "Smooth", "t")
};
/// Halo node: the mean of the 3 x 3 neighbourhood (halo 1 px), with a primary input.
struct Smooth;
impl Node for Smooth {
    fn spec(&self) -> &'static NodeSpec {
        &SMOOTH
    }
    fn halo_m(&self, _p: &Params, px: f64, _input: &str) -> f64 {
        px
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
        let [dx, dy] = a
            .region
            .offset_of(&ctx.region())
            .ok_or_else(|| NodeError::Contract("smooth: input does not cover the region".into()))?;
        let f = Field::from_fn(FieldKind::Height, ctx.region(), |x, y, _| {
            let (cx, cy) = (x + dx, y + dy);
            let mut sum = 0.0;
            for j in cy - 1..=cy + 1 {
                for i in cx - 1..=cx + 1 {
                    sum += a.get(i, j, 0).unwrap_or(0.0);
                }
            }
            sum / 9.0
        });
        ctx.set("height", f);
        Ok(())
    }
}

// ---- helpers ---------------------------------------------------------------------------------

fn executor() -> ParallelExecutor {
    let mut reg = Registry::new();
    reg.add(Source);
    reg.add(Flat);
    reg.add(Smooth);
    assert!(reg.problems().is_empty(), "{:?}", reg.problems());
    ParallelExecutor::new(Arc::new(Engine::new(
        Arc::new(reg),
        Budget::new(BUDGET_BYTES),
    )))
}

fn opts() -> EvalOpts {
    EvalOpts {
        threads: Some(3),
        ..EvalOpts::default()
    }
}

/// Source -> Smooth; `group` goes on the Smooth node. Returns the graph and its output.
fn chain(group: &[(&str, ParamValue)]) -> (GraphDoc, PortRef) {
    let mut g = GraphDoc::new();
    let s = g.add_node(NodeDoc::new("t.source"));
    let mut n = NodeDoc::new("t.smooth");
    for (k, v) in group {
        n.params.set(*k, v.clone());
    }
    let m = g.add_node(n);
    g.connect(Edge {
        from: PortRef::new(s, "height"),
        to: PortRef::new(m, "a"),
        slot: 0,
    })
    .unwrap();
    (g, PortRef::new(m, "height"))
}

/// One node of type `ty` with `group`.
fn single(ty: &str, group: &[(&str, ParamValue)]) -> (GraphDoc, PortRef) {
    let mut g = GraphDoc::new();
    let mut n = NodeDoc::new(ty);
    for (k, v) in group {
        n.params.set(*k, v.clone());
    }
    let id: NodeId = g.add_node(n);
    (g, PortRef::new(id, "height"))
}

fn snap(g: &GraphDoc) -> GraphSnapshot {
    GraphSnapshot::new(g.clone(), 1)
}

fn region() -> Region {
    Region::on_grid(16.0, 37, -21, 300, 260)
}

fn direct(ex: &ParallelExecutor, g: &GraphDoc, t: &PortRef, r: Region) -> Arc<Field> {
    let d: Data = ex
        .evaluate(&snap(g), t, r, &opts(), &CancelToken::new())
        .result
        .unwrap();
    d.as_field().unwrap().clone()
}

fn target_key(ex: &ParallelExecutor, g: &GraphDoc, t: &PortRef) -> [u8; 32] {
    let plan = ex.engine().plan(&snap(g), t, region(), &opts()).unwrap();
    plan.steps[plan.target].key.0
}

fn all_defaults() -> Vec<(&'static str, ParamValue)> {
    PARAMS.iter().map(|p| (p.id, p.default_value())).collect()
}

fn shaped_group() -> Vec<(&'static str, ParamValue)> {
    vec![
        (INVERT, ParamValue::Bool(true)),
        (GAIN, ParamValue::Float(1.3)),
        (GAMMA, ParamValue::Float(0.7)),
        (CLAMP, ParamValue::Bool(true)),
        (MIX, ParamValue::Float(0.4)),
    ]
}

// ---- tests -----------------------------------------------------------------------------------

#[test]
fn an_all_default_group_keeps_the_bits_and_the_cache_key() {
    let ex = executor();
    let (plain, t) = chain(&[]);
    let (defaults, _) = chain(&all_defaults());
    let want = direct(&ex, &plain, &t, region());
    let got = direct(&executor(), &defaults, &t, region());
    assert!(got.bits_eq(&want));
    assert_eq!(target_key(&ex, &plain, &t), target_key(&ex, &defaults, &t));
}

#[test]
fn the_group_follows_its_formula_with_the_primary_input() {
    let ex = executor();
    let (plain, t) = chain(&[]);
    let (shaped, _) = chain(&shaped_group());
    let out = direct(&ex, &plain, &t, region());
    let (source, s) = single("t.source", &[]);
    let input = direct(&ex, &source, &s, region());
    let raw = shaped_group()
        .into_iter()
        .fold(Params::new(), |p, (k, v)| p.with(k, v));
    let a = Adjust::from_raw(&raw).unwrap().unwrap();
    let range = opts().world.height_range;
    let want = a.apply(&out, Some(&input), range).unwrap();
    let got = direct(&ex, &shaped, &t, region());
    assert!(got.bits_eq(&want));
    assert!(!got.bits_eq(&out));
}

#[test]
fn tiled_equals_whole_bit_for_bit() {
    let (g, t) = chain(&shaped_group());
    let r = region();
    let want = direct(&executor(), &g, &t, r);
    let tiles = TiledOpts {
        tile_px: 64,
        force: true,
        ..TiledOpts::default()
    };
    let out = evaluate_tiled(
        &executor(),
        &snap(&g),
        &t,
        r,
        &opts(),
        &tiles,
        &CancelToken::new(),
    );
    assert!(out.stats.tiles > 1);
    let got = out.result.unwrap().assemble().unwrap();
    assert!(got.as_field().unwrap().bits_eq(&want));
}

#[test]
fn nodes_without_the_flag_ignore_the_group() {
    assert!(!adjust::supports(&FLAT));
    let ex = executor();
    let (plain, t) = single("t.flat_source", &[]);
    let (inverted, _) = single("t.flat_source", &[(INVERT, ParamValue::Bool(true))]);
    let want = direct(&ex, &plain, &t, region());
    assert!(direct(&ex, &inverted, &t, region()).bits_eq(&want));
    assert_eq!(target_key(&ex, &plain, &t), target_key(&ex, &inverted, &t));
}

#[test]
fn a_source_node_is_adjusted_without_an_input() {
    let ex = executor();
    let (plain, t) = single("t.source", &[]);
    let (inverted, _) = single("t.source", &[(INVERT, ParamValue::Bool(true))]);
    let out = direct(&ex, &plain, &t, region());
    let got = direct(&ex, &inverted, &t, region());
    let (lo, hi) = opts().world.height_range;
    for (g, o) in got.data().iter().zip(out.data()) {
        assert!((g - (lo + hi - o)).abs() <= 1e-3, "{g} vs {o}");
    }
}

#[test]
fn the_mask_blend_runs_after_the_group() {
    let ex = executor();
    let mut group = shaped_group();
    group.push((STRENGTH_PARAM, ParamValue::Float(0.0)));
    let (g, t) = chain(&group);
    let (source, s) = single("t.source", &[]);
    let input = direct(&ex, &source, &s, region());
    assert!(direct(&ex, &g, &t, region()).bits_eq(&input));
}

#[test]
fn a_changed_group_changes_the_cache_key_and_the_result() {
    let ex = executor();
    let (a, t) = chain(&[(GAMMA, ParamValue::Float(0.5))]);
    let (b, _) = chain(&[(GAMMA, ParamValue::Float(2.0))]);
    assert_ne!(target_key(&ex, &a, &t), target_key(&ex, &b, &t));
    let ra = direct(&ex, &a, &t, region());
    let rb = direct(&ex, &b, &t, region());
    assert!(!ra.bits_eq(&rb));
}

#[test]
fn a_wrong_value_type_fails_the_node() {
    let ex = executor();
    let (g, t) = chain(&[(GAIN, ParamValue::Text("two".into()))]);
    let out = ex.evaluate(&snap(&g), &t, region(), &opts(), &CancelToken::new());
    assert!(out.result.is_err());
}
