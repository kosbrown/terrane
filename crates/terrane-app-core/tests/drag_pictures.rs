//! A constant drag of a slider: the 3D view gets pictures while the drag goes on, also when an
//! edit comes faster than the node works, and the end of the drag gives the last value.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use terrane_app_core::engine_bridge::{EngineBridge, NodeState};
use terrane_app_core::state::document::Document;
use terrane_app_core::state::prefs::{PerfPrefs, PreviewPrefs};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::eval::budget::Budget;
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{NodeDoc, NodeId};
use terrane_core::node::Node;
use terrane_core::params::{ParamSpec, ParamValue};
use terrane_core::registry::Registry;
use terrane_core::spec::{NodeSpec, OutputSpec};

/// The time of one edit in a drag: one frame of a screen with 60 frames each second.
const EDIT: Duration = Duration::from_millis(16);
/// The work of the node for one picture.
const WORK: Duration = Duration::from_millis(60);
const WAIT: Duration = Duration::from_secs(30);

static PARAMS: &[ParamSpec] = &[ParamSpec::float("v", "Value", -1e6, 1e6, 0.0)];
static SPEC: NodeSpec = NodeSpec {
    params: PARAMS,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("t.slow", "Slow", "t")
};
/// A constant that takes [`WORK`]; a negative value fails, and 1 gives a warning.
struct Slow;
impl Node for Slow {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let end = Instant::now() + WORK;
        while Instant::now() < end {
            ctx.cancelled()?;
            std::thread::sleep(Duration::from_millis(1));
        }
        let v = ctx.p().float32("v")?;
        if v < 0.0 {
            return Err(NodeError::Failed("below zero".into()));
        }
        if v == 1.0 {
            ctx.warn("one".into());
        }
        ctx.set("height", Field::filled(FieldKind::Height, ctx.region(), v));
        Ok(())
    }
}

struct Drag {
    bridge: EngineBridge,
    doc: Document,
    node: NodeId,
    /// The document revision and the value of each request.
    asked: BTreeMap<u64, (u64, f32)>,
    /// (generation, (revision, value)) of each picture.
    pictures: Vec<(u64, (u64, f32))>,
}

impl Drag {
    fn new() -> Self {
        let mut r = Registry::new();
        r.add(Slow);
        let mut doc = Document::new("t");
        let node = doc.project.graph.add_node(NodeDoc::new("t.slow"));
        Self {
            bridge: EngineBridge::with_budget(Arc::new(r), Budget::new(1 << 30)),
            doc,
            node,
            asked: BTreeMap::new(),
            pictures: Vec::new(),
        }
    }

    fn set(&mut self, v: f32, dragging: bool) {
        let g = &mut self.doc.project.graph;
        g.set_param(self.node, "v", Some(ParamValue::Float(v.into())))
            .unwrap();
        self.doc.mark_dirty(); // an edit: the next revision
        let generation = self.bridge.request_preview(&self.doc, None, dragging);
        self.asked
            .insert(generation.unwrap(), (self.doc.revision(), v));
    }

    fn look(&mut self) {
        self.bridge.poll();
        if let Some(l) = self.bridge.latest() {
            let v = l.data.as_field().unwrap().data()[0];
            let picture = (l.generation, (l.revision, v));
            if self.pictures.last() != Some(&picture) {
                self.pictures.push(picture);
            }
        }
    }

    /// Edits at 60 Hz for `time`, and longer on a busy computer: until there are `pictures`.
    fn drag(&mut self, time: Duration, pictures: usize, value: impl Fn(u32) -> f32) {
        let start = Instant::now();
        for i in 1.. {
            self.set(value(i), true);
            std::thread::sleep((EDIT * i).saturating_sub(start.elapsed()));
            self.look();
            let t = start.elapsed();
            if t >= time && self.pictures.len() >= pictures || t >= WAIT {
                println!("{i} edits, {} pictures in {t:.1?}", self.pictures.len());
                break;
            }
        }
    }
}

#[test]
fn pictures_come_during_a_constant_drag() {
    let mut d = Drag::new();
    d.drag(Duration::from_secs(2), 11, |i| i as f32);
    assert!(d.pictures.len() > 10, "{:?}", d.pictures);
    // each picture shows the value of its own request, and none is older than the one before
    assert!(d.pictures.windows(2).all(|w| w[0].0 < w[1].0));
    assert!(d.pictures.iter().all(|(g, v)| d.asked[g] == *v));
    // the node is at work on a newer value
    assert_eq!(d.bridge.statuses()[&d.node].state, NodeState::Computing);

    let last = d.pictures.last().unwrap().0;
    d.set(5000.0, false);
    assert!(d.bridge.wait_idle(WAIT));
    d.look();
    let l = d.bridge.latest().unwrap();
    assert!(l.generation > last);
    assert_eq!(l.generation, d.bridge.generation_issued());
    assert_eq!(l.data.as_field().unwrap().data()[0], 5000.0);
    assert!(l.res > 512, "the full ladder: {}", l.res);
    assert_eq!(d.bridge.statuses()[&d.node].state, NodeState::Done);
}

#[test]
fn a_failure_of_an_old_value_is_not_shown() {
    let mut d = Drag::new();
    // every other value fails
    d.drag(Duration::from_secs(1), 1, |i| {
        if i % 2 == 0 { i as f32 } else { -1.0 }
    });
    assert!(d.pictures.iter().all(|(_, (_, v))| *v > 0.0));
    let s = &d.bridge.statuses()[&d.node];
    assert_eq!(s.state, NodeState::Computing);
    assert!(d.bridge.issues().is_empty(), "{:?}", d.bridge.issues());
    d.set(7.0, false);
    assert!(d.bridge.wait_idle(WAIT));
    assert!(d.bridge.issues().is_empty(), "{:?}", d.bridge.issues());
}

/// The picture of an old value is made and kept in the cache; when the drag comes back to that
/// value, the node does not run again, and its warning is there.
#[test]
fn a_warning_of_an_old_value_comes_back_with_the_value() {
    let mut d = Drag::new();
    d.set(1.0, true);
    std::thread::sleep(Duration::from_millis(50)); // it runs
    d.set(2.0, true);
    let end = Instant::now() + WAIT;
    while d.pictures.is_empty() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
        d.look();
    }
    assert_eq!(d.pictures[0].1.1, 1.0);
    assert!(d.bridge.issues().is_empty(), "{:?}", d.bridge.issues());
    d.bridge.set_prefs(
        &PerfPrefs::default(),
        &PreviewPrefs {
            res_cap: 256,
            ..PreviewPrefs::default()
        },
    );
    d.set(1.0, false);
    assert!(d.bridge.wait_idle(WAIT));
    assert_eq!(d.bridge.statuses()[&d.node].state, NodeState::Cached);
    let texts: Vec<String> = d.bridge.issues().into_iter().map(|i| i.text).collect();
    assert_eq!(texts, ["one"]);
}
