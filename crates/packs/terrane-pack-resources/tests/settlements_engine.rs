//! Settlements through the engine: the same places in a preview and in a build, the same tiles,
//! the same result with and without Resource Map, and the action Keep places
//! (docs/dev/v127/P3.md, sections 1, 8 and 11).

#![allow(clippy::unwrap_used)]

mod common;
mod settle_worlds;

use settle_worlds::natural;
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, MemBackend, Quality, ViewInfo};
use terrane_core::data::{Data, PortKind};
use terrane_core::error::NodeError;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::{ActionResult, Node};
use terrane_core::params::ParamValue;
use terrane_core::points::PointSet;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{Locality, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;
use terrane_pack_resources::settle::own::{self, MY_PLACES, OwnPlace};
use terrane_pack_resources::settlements::{KEEP_PLACES, Settlements};

/// The ground of the wet test world as a node that gives the same height at each size. `up` lifts
/// the ground a little, as a person does with a brush.
struct Ground;

const fn ground() -> NodeSpec {
    const PARAMS: &[terrane_core::params::ParamSpec] = &[terrane_core::params::ParamSpec::new(
        "up",
        "Up",
        terrane_core::params::ParamKind::Bool { default: false },
    )];
    const OUTPUTS: &[OutputSpec] = &[OutputSpec::new("height", "Height", PortKind::Height)];
    NodeSpec {
        params: PARAMS,
        outputs: OUTPUTS,
        locality: Locality::Pointwise,
        ..NodeSpec::new("test.ground", "Ground", "t")
    }
}

static GROUND: NodeSpec = ground();

impl Node for Ground {
    fn spec(&self) -> &'static NodeSpec {
        &GROUND
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        let up = ctx.p().bool("up")?;
        let w = natural(2);
        let mut f = Field::new(FieldKind::Height, r);
        for y in 0..r.h {
            for x in 0..r.w {
                let p = r.pixel_center(i64::from(x), i64::from(y));
                let far = p.distance(glam::DVec2::new(6000.0, 9000.0));
                let hill = if up {
                    (60.0 - 0.03 * far).max(0.0)
                } else {
                    0.0
                };
                f.set(x, y, 0, ((w.height)(p.x, p.y) + hill) as f32);
            }
        }
        ctx.set("height", f);
        Ok(())
    }
}

struct Rig {
    engine: Engine,
    graph: GraphDoc,
    ground: NodeId,
    node: NodeId,
    world: WorldInfo,
    /// Each request calculates everything again.
    fresh: bool,
}

impl Rig {
    fn new(with_resource_map: bool) -> Self {
        let mut r = Registry::new();
        r.add(Ground);
        terrane_pack_resources::register(&mut r);
        let mut graph = GraphDoc::new();
        let ground = graph.add_node(NodeDoc::new("test.ground"));
        let node = graph.add_node(NodeDoc::new("resources.settlements"));
        let mut wire = |from: (NodeId, &str), to: (NodeId, &str)| {
            graph
                .connect(Edge {
                    from: PortRef::new(from.0, from.1),
                    to: PortRef::new(to.0, to.1),
                    slot: 0,
                })
                .unwrap();
        };
        wire((ground, "height"), (node, "height"));
        if with_resource_map {
            let map = graph.add_node(NodeDoc::new("resources.resource_map"));
            let mut wire = |from: (NodeId, &str), to: (NodeId, &str)| {
                graph
                    .connect(Edge {
                        from: PortRef::new(from.0, from.1),
                        to: PortRef::new(to.0, to.1),
                        slot: 0,
                    })
                    .unwrap();
            };
            wire((ground, "height"), (map, "height"));
            wire((map, "masks"), (node, "masks"));
            wire((map, "places"), (node, "mineral_places"));
        }
        Self {
            engine: Engine::new(Arc::new(r), Budget::new(4 << 30)),
            graph,
            ground,
            node,
            world: natural(2).info,
            fresh: false,
        }
    }

    fn set(&mut self, id: &str, v: ParamValue) {
        let node = self.graph.nodes.get_mut(&self.node).unwrap();
        node.params.set(id, v);
    }

    fn years(&mut self, years: f64) -> Arc<PointSet> {
        self.set("years", ParamValue::Float(years));
        self.places(&EvalOpts::build(1024), 1024)
    }

    fn get(&self, from: &PortRef, opts: &EvalOpts, r: Region) -> Data {
        let opts = EvalOpts {
            world: self.world.clone(),
            bypass_cache: self.fresh,
            ..opts.clone()
        };
        let snap = GraphSnapshot::new(self.graph.clone(), 0);
        let token = CancelToken::new();
        self.engine.evaluate(&snap, from, r, &opts, &token).unwrap()
    }

    fn places(&self, opts: &EvalOpts, res: u32) -> Arc<PointSet> {
        self.points("places", opts, res)
    }

    fn points(&self, port: &str, opts: &EvalOpts, res: u32) -> Arc<PointSet> {
        let from = PortRef::new(self.node, port);
        // a part of the map is enough: the simulation always reads the whole world
        let mut r = self.world.grid_region(res);
        (r.w, r.h) = (64, 64);
        match self.get(&from, opts, r) {
            Data::Points(p) => p,
            _ => panic!("no points"),
        }
    }

    fn field(&self, port: &str, r: Region) -> Arc<Field> {
        let from = PortRef::new(self.node, port);
        match self.get(&from, &EvalOpts::build(1024), r) {
            Data::Field(f) => f,
            _ => panic!("{port} is no field"),
        }
    }

    /// Runs the action as the app does: all inputs on the whole world with 1024 pixels.
    fn keep(&self) -> ParamValue {
        let snap = GraphSnapshot::new(self.graph.clone(), 0);
        let r = self.world.preview_region(self.world.preview_res(1024));
        let spec = Settlements.spec();
        let mut b = MemBackend::new(spec, r)
            .with_world(self.world.clone())
            .with_seed(self.world.seed)
            .with_quality(Quality::Final)
            .with_params(&self.graph.nodes[&self.node].params)
            .unwrap();
        for i in spec.inputs {
            for from in snap.inputs(self.node, i.id) {
                b = b.input(i.id, self.get(from, &EvalOpts::default(), r));
            }
        }
        let done = b.run_action(&Settlements, KEEP_PLACES, ViewInfo::default(), None);
        match done.unwrap() {
            ActionResult::ParamEdits(mut e) => {
                assert_eq!((e.len(), e[0].param.as_str()), (1, MY_PLACES));
                e.remove(0).value
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_preview_and_a_build_have_the_same_places() {
    let mut rig = Rig::new(true);
    rig.fresh = true;
    rig.set("years", ParamValue::Float(800.0));
    let preview = rig.places(&EvalOpts::default(), 512);
    assert!(preview.len() > 10, "{}", preview.len());
    assert!(*rig.places(&EvalOpts::default(), 1024) == *preview);
    for res in [1024, 4096] {
        let build = rig.places(&EvalOpts::build(1024), res);
        assert!(*build == *preview, "{res}");
    }
    for threads in [1, 2, 7] {
        let pool = EvalPool::new("places", threads, 0).unwrap();
        let build = pool.install(|| rig.places(&EvalOpts::build(1024), 1024));
        assert!(*build == *preview, "{threads} threads");
    }
}

/// The points of the houses: the same in each size and with each number of threads, also with
/// Dots, and with My places only as the same places have in the history.
#[test]
fn houses_come_in_each_size_and_mode() {
    let mut rig = Rig::new(true);
    rig.fresh = true;
    rig.set("years", ParamValue::Float(800.0));
    let houses = |rig: &Rig| rig.points("houses", &EvalOpts::build(1024), 1024);
    let first = houses(&rig);
    assert!(first.len() > 200, "{}", first.len());
    assert!(*rig.points("houses", &EvalOpts::default(), 512) == *first);
    assert!(*rig.points("houses", &EvalOpts::build(1024), 4096) == *first);
    for threads in [1, 7] {
        let pool = EvalPool::new("houses", threads, 0).unwrap();
        assert!(
            *pool.install(|| houses(&rig)) == *first,
            "{threads} threads"
        );
    }
    let people: f32 = (rig.years(800.0).extra.column("people").unwrap().iter()).sum();
    let in_each = people / first.len() as f32;
    assert!((3.0..8.0).contains(&in_each), "{in_each} people in a house");
    rig.set("draw_as", ParamValue::Enum("dots".into()));
    assert!(*houses(&rig) == *first);
    let kept = rig.keep();
    rig.set(MY_PLACES, kept);
    rig.set("come_from", ParamValue::Enum("mine".into()));
    let mine = houses(&rig);
    assert!(
        mine.len().abs_diff(first.len()) * 20 < first.len(),
        "{}",
        mine.len()
    );
}

#[test]
fn tiles_give_the_whole_picture() {
    let mut rig = Rig::new(true);
    rig.set("years", ParamValue::Float(400.0));
    // 8 m pixels, a third of the world in each direction
    let whole = Region::on_grid(8.0, 300, 500, 660, 660);
    for port in [
        "map",
        "buildings",
        "fields",
        "forest_left",
        "people_per_km2",
    ] {
        let one = rig.field(port, whole);
        for t in 0..9 {
            let r = Region::on_grid(8.0, 300 + 220 * (t % 3), 500 + 220 * (t / 3), 220, 220);
            let part = rig.field(port, r);
            for y in 0..220 {
                for x in 0..220 {
                    for c in 0..part.channels {
                        let at = [x + 220 * (t % 3) as u32, y + 220 * (t / 3) as u32];
                        let (a, b) = (part.get(x, y, c), one.get(at[0], at[1], c));
                        let same = a.map(f32::to_bits) == b.map(f32::to_bits);
                        assert!(same, "{port} tile {t} at {x} {y}: {a:?} {b:?}");
                    }
                }
            }
        }
    }
}

/// Without the wire the node calculates the values with the first settings of Resource Map.
#[test]
fn a_graph_with_resource_map_has_the_same_places() {
    let (mut with, mut without) = (Rig::new(true), Rig::new(false));
    let (a, b) = (with.years(800.0), without.years(800.0));
    assert!(a.len() > 10);
    assert!(*a == *b);
}

/// After Keep places the same ground gives the same history, before and after the kept year.
#[test]
fn kept_places_repeat_the_history_in_the_app() {
    let mut rig = Rig::new(true);
    let years = [0.0, 200.0, 400.0, 800.0];
    let free = years.map(|y| rig.years(y));
    rig.years(400.0);
    let kept = rig.keep();
    assert_eq!(rows(&kept), free[2].len());
    rig.set(MY_PLACES, kept.clone());
    // the button again changes nothing
    assert_eq!(rig.keep(), kept);
    for (y, free) in years.iter().zip(&free) {
        // only the rows in My places are new
        let mut again = (*rig.years(*y)).clone();
        let row = free.extra.column("row").unwrap().to_vec();
        again.extra.set("row", row);
        assert!(again == **free, "{y}");
    }
}

/// A small change of the ground moves no kept place.
#[test]
fn a_change_of_the_ground_moves_no_kept_place() {
    let mut rig = Rig::new(true);
    let before = rig.years(400.0);
    let kept = rig.keep();
    let lift = |rig: &mut Rig| {
        let ground = rig.graph.nodes.get_mut(&rig.ground).unwrap();
        ground.params.set("up", ParamValue::Bool(true));
    };
    lift(&mut rig);
    let free = rig.years(400.0);
    assert!(free.pos != before.pos, "the change is too small");
    rig.set(MY_PLACES, kept);
    assert_eq!(rig.years(400.0).pos, before.pos);
    let later = rig.years(800.0);
    assert!(later.len() > before.len());
    assert_eq!(later.pos[..before.len()], before.pos[..]);
}

/// A place with a fixed number of people keeps it, also after Keep places.
#[test]
fn a_fixed_number_of_people_stays() {
    let mut rig = Rig::new(true);
    let first = rig.years(0.0).pos[0];
    let one = OwnPlace {
        people: 3000,
        ..OwnPlace::at(first.into())
    };
    rig.set(MY_PLACES, own::write(&[one]));
    let people = |p: &PointSet| p.extra.column("people").unwrap()[0];
    assert_eq!(people(&rig.years(0.0)), 3000.0);
    let before = rig.years(200.0);
    assert_eq!(people(&before), 3000.0);
    let kept = rig.keep();
    rig.set(MY_PLACES, kept.clone());
    assert_eq!(rig.keep(), kept);
    let after = rig.years(200.0);
    assert_eq!(after.pos, before.pos);
    assert_eq!(after.extra.column("people"), before.extra.column("people"));
}

/// Dots change only the picture, and tiles agree.
#[test]
fn dots_change_only_the_picture() {
    let mut rig = Rig::new(true);
    rig.set("years", ParamValue::Float(400.0));
    let whole = Region::on_grid(32.0, 0, 0, 500, 500);
    let read = |rig: &Rig| {
        ["map", "buildings", "fields", "forest_left"].map(|port| rig.field(port, whole))
    };
    let houses = read(&rig);
    rig.set("draw_as", ParamValue::Enum("dots".into()));
    let dots = read(&rig);
    assert!(houses[0].data() != dots[0].data());
    for k in 1..4 {
        assert!(houses[k].data() == dots[k].data(), "{k}");
    }
    for t in 0..4u32 {
        let (x0, y0) = (250 * (t % 2), 250 * (t / 2));
        let part = rig.field("map", Region::on_grid(32.0, x0.into(), y0.into(), 250, 250));
        for (x, y) in (0..250).flat_map(|y| (0..250).map(move |x| (x, y))) {
            for c in 0..part.channels {
                assert_eq!(part.get(x, y, c), dots[0].get(x0 + x, y0 + y, c));
            }
        }
    }
}

fn rows(v: &ParamValue) -> usize {
    match v {
        ParamValue::List(rows) => rows.len(),
        other => panic!("{other:?}"),
    }
}
