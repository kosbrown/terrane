//! Nodes that run only when a test opens them, one type for each category, so a test sees a
//! preview while it calculates. Each node takes one of the [`OPEN`] tickets before it runs.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef};
use terrane_core::node::Node;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue};
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, Locality, NodeSpec, OutputSpec};

/// How many more nodes may run.
pub static OPEN: AtomicI64 = AtomicI64::new(0);
/// The widest region that may run: a later rung waits.
pub static OPEN_PX: AtomicI64 = AtomicI64::new(i64::MAX);
/// Held by each test that uses [`OPEN`].
pub static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "order",
        "Order",
        ParamKind::Int {
            min: 0,
            max: 1_000_000,
            default: 0,
        },
    ),
    ParamSpec::new("fail", "Fail", ParamKind::Bool { default: false }),
];

static INPUTS: [InputSpec; 2] = [
    InputSpec::new("a", "A", PortKind::Height).optional(),
    InputSpec::new("b", "B", PortKind::Height).optional(),
];
static OUTPUTS: [OutputSpec; 1] = [OutputSpec::new("height", "Height", PortKind::Height)];

const fn spec(id: &'static str, category: &'static str) -> NodeSpec {
    NodeSpec {
        params: PARAMS,
        inputs: &INPUTS,
        outputs: &OUTPUTS,
        // not Pointwise: the result of each node is stored
        locality: Locality::Halo,
        ..NodeSpec::new(id, "Gate", category)
    }
}

pub static SPECS: [NodeSpec; 10] = [
    spec("gate.landform", "landform"),
    spec("gate.erosion", "erosion"),
    spec("gate.water", "water"),
    spec("gate.weather", "weather"),
    spec("gate.rock", "rock"),
    spec("gate.route", "route"),
    spec("gate.color", "color"),
    spec("gate.resources", "resources"),
    spec("gate.mask", "mask"),
    spec("gate.output", "output"),
];

struct Gate(&'static NodeSpec);

impl Node for Gate {
    fn spec(&self) -> &'static NodeSpec {
        self.0
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let order = ctx.p().int("order")?;
        let wide = i64::from(ctx.region().w);
        let ticket = |n: i64| (n > 0).then_some(n - 1);
        loop {
            ctx.cancelled()?;
            let open = wide <= OPEN_PX.load(Ordering::SeqCst);
            let (set, get) = (Ordering::SeqCst, Ordering::SeqCst);
            if open && OPEN.fetch_update(set, get, ticket).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        if ctx.p().bool("fail")? {
            return Err(NodeError::Failed("on purpose".into()));
        }
        // a value of its own for each node, so no two have the same cache key
        ctx.set(
            "height",
            Field::filled(FieldKind::Height, ctx.region(), order as f32),
        );
        Ok(())
    }
}

pub fn register(r: &mut Registry) {
    for s in &SPECS {
        r.add(Gate(s));
    }
}

/// The type of node `i` of [`graph`]: the categories come in groups, as in a real graph.
pub fn type_of(i: usize, nodes: usize) -> &'static NodeSpec {
    &SPECS[(i * SPECS.len() / nodes).min(SPECS.len() - 1)]
}

/// `nodes` nodes in three strands that meet at the last node.
pub fn graph(nodes: usize) -> (GraphDoc, Vec<NodeId>) {
    let mut g = GraphDoc::new();
    let mut ids: Vec<NodeId> = Vec::new();
    for i in 0..nodes {
        let mut n = NodeDoc::new(type_of(i, nodes).type_id);
        n.params.set("order", ParamValue::Int(i as i64));
        n.pos = [(i / 3) as f32 * 224.0, (i % 3) as f32 * 160.0];
        let id = g.add_node(n);
        let mut wire = |from: usize, port: &str| {
            g.connect(Edge {
                from: PortRef::new(ids[from], "height"),
                to: PortRef::new(id, port),
                slot: 0,
            })
            .expect("wire");
        };
        if i >= 3 {
            wire(i - 3, "a");
        }
        if i >= 3 && i + 2 >= nodes {
            wire(i - 1, "b");
        }
        ids.push(id);
    }
    if (2..=3).contains(&nodes) {
        for i in 1..nodes {
            g.connect(Edge {
                from: PortRef::new(ids[i - 1], "height"),
                to: PortRef::new(ids[i], "a"),
                slot: 0,
            })
            .expect("wire");
        }
    }
    (g, ids)
}
